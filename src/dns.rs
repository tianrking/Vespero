//! P2-2: hostname resolution bound to the tunnel device.
//!
//! When `dns_over_tun` is enabled and the target is a domain (not an IP
//! literal), the A/AAAA lookup is performed with a hand-rolled UDP DNS query
//! sent from a socket bound (`SO_BINDTODEVICE`) to the tun device. Because the
//! relay's policy routing directs `oif=<dev>` traffic through the tunnel, the
//! query itself egresses via the VPN — closing the DNS-leak gap that the system
//! resolver would otherwise leave open.
//!
//! On non-Linux hosts there is no `SO_BINDTODEVICE`, so we fall back to the
//! system resolver (matching the relay's existing platform behavior).

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

#[cfg(any(target_os = "linux", test))]
use std::net::{Ipv4Addr, Ipv6Addr};

use anyhow::{Context, bail};
use tracing::warn;

/// Resolve `host:port` to candidate socket addresses.
pub fn resolve_target(
    host: &str,
    port: u16,
    dev: &str,
    dns_over_tun: bool,
    dns_server: &str,
) -> anyhow::Result<Vec<SocketAddr>> {
    if dns_over_tun && !is_ip_literal(host) {
        match dns_server.parse::<IpAddr>() {
            Ok(server) => match query_over_device(host, server, dev) {
                Ok(ips) if !ips.is_empty() => {
                    return Ok(ips
                        .into_iter()
                        .map(|ip| SocketAddr::new(ip, port))
                        .collect());
                }
                Ok(_) => warn!("dns-over-tun: no records for {host}; falling back"),
                Err(err) => warn!("dns-over-tun failed for {host}: {err}; falling back"),
            },
            Err(_) => warn!("invalid VESPERO_DNS_SERVER '{dns_server}'; falling back"),
        }
    }

    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .with_context(|| format!("resolve {host}:{port}"))?
        .collect();
    if addrs.is_empty() {
        bail!("no addresses resolved for {host}:{port}");
    }
    Ok(addrs)
}

fn is_ip_literal(host: &str) -> bool {
    host.parse::<IpAddr>().is_ok()
}

#[cfg(target_os = "linux")]
fn query_over_device(host: &str, server: IpAddr, dev: &str) -> anyhow::Result<Vec<IpAddr>> {
    use std::time::Duration;

    if host.is_empty() || !host.is_ascii() {
        bail!("dns-over-tun only supports ASCII hostnames");
    }

    let socket = socket2::Socket::new(
        socket2::Domain::for_address(SocketAddr::new(server, 0)),
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )
    .context("create dns socket")?;
    crate::proxy::bind_to_device(&socket, dev).context("bind dns socket to device")?;
    let socket: std::net::UdpSocket = socket.into();
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;

    let mut results = Vec::new();
    // Query A first, then AAAA; either may legitimately be empty.
    for qtype in [QTYPE_A, QTYPE_AAAA] {
        match query_once(&socket, host, server, qtype) {
            Ok(ips) => results.extend(ips),
            Err(err) => warn!("dns-over-tun {host} qtype={qtype}: {err}"),
        }
    }
    Ok(results)
}

#[cfg(target_os = "linux")]
fn query_once(
    socket: &std::net::UdpSocket,
    host: &str,
    server: IpAddr,
    qtype: u16,
) -> anyhow::Result<Vec<IpAddr>> {
    let query = build_query(host, qtype);
    socket
        .send_to(&query, SocketAddr::new(server, 53))
        .context("dns send")?;
    let mut buf = [0u8; 1024];
    let (len, _) = socket.recv_from(&mut buf).context("dns recv")?;
    if len < 12 {
        bail!("truncated dns response");
    }
    // Validate the echo transaction id to discard unrelated datagrams.
    if buf[..2] != query[..2] {
        bail!("dns transaction id mismatch");
    }
    let rcode = buf[3] & 0x0f;
    if rcode != 0 {
        bail!("dns rcode={rcode}");
    }
    parse_answers(&buf[..len], qtype)
}

#[cfg(any(target_os = "linux", test))]
const QTYPE_A: u16 = 1;
#[cfg(any(target_os = "linux", test))]
const QTYPE_AAAA: u16 = 28;

#[cfg(any(target_os = "linux", test))]
fn build_query(host: &str, qtype: u16) -> Vec<u8> {
    // Fixed transaction id; this is a one-shot lookup, not correlated across
    // many concurrent queries, so a constant is fine and keeps it deterministic.
    let mut buf = Vec::with_capacity(32 + host.len());
    buf.extend_from_slice(&[0x12, 0x34]); // id
    buf.extend_from_slice(&[0x01, 0x00]); // flags: standard query, RD=1
    buf.extend_from_slice(&[0x00, 0x01]); // QDCOUNT
    buf.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x00]); // AN/NS/AR
    for label in host.split('.') {
        let bytes = label.as_bytes();
        // Length validated by caller (ASCII hostname, labels < 63 in practice).
        buf.push(bytes.len() as u8);
        buf.extend_from_slice(bytes);
    }
    buf.push(0); // root label
    buf.extend_from_slice(&qtype.to_be_bytes());
    buf.extend_from_slice(&[0x00, 0x01]); // QCLASS IN
    buf
}

#[cfg(any(target_os = "linux", test))]
fn parse_answers(msg: &[u8], wanted_qtype: u16) -> anyhow::Result<Vec<IpAddr>> {
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let ancount = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let mut offset = 12usize;
    // Skip the question section.
    for _ in 0..qdcount {
        offset = skip_name(msg, offset)?;
        offset = offset
            .checked_add(4)
            .ok_or_else(|| anyhow::anyhow!("dns question overflow"))?;
    }
    let mut out = Vec::new();
    for _ in 0..ancount {
        offset = skip_name(msg, offset)?;
        if offset + 10 > msg.len() {
            bail!("dns answer header truncated");
        }
        let atype = u16::from_be_bytes([msg[offset], msg[offset + 1]]);
        let aclass = u16::from_be_bytes([msg[offset + 2], msg[offset + 3]]);
        let rdlength = u16::from_be_bytes([msg[offset + 8], msg[offset + 9]]) as usize;
        offset += 10;
        if offset + rdlength > msg.len() {
            bail!("dns rdata truncated");
        }
        if aclass == 1 && atype == wanted_qtype {
            match (atype, rdlength) {
                (QTYPE_A, 4) => {
                    out.push(IpAddr::V4(Ipv4Addr::new(
                        msg[offset],
                        msg[offset + 1],
                        msg[offset + 2],
                        msg[offset + 3],
                    )));
                }
                (QTYPE_AAAA, 16) => {
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(&msg[offset..offset + 16]);
                    out.push(IpAddr::V6(Ipv6Addr::from(octets)));
                }
                _ => {}
            }
        }
        offset += rdlength;
    }
    Ok(out)
}

/// Advance past a (possibly compressed) DNS name, returning the offset just
/// past the terminating root label or pointer.
#[cfg(any(target_os = "linux", test))]
fn skip_name(msg: &[u8], mut offset: usize) -> anyhow::Result<usize> {
    let mut jumps = 0u32;
    loop {
        if offset >= msg.len() {
            bail!("dns name ran past end of message");
        }
        let len = msg[offset];
        if len == 0 {
            return Ok(offset + 1);
        }
        if (len & 0xc0) == 0xc0 {
            // Compression pointer; name ends two bytes after the pointer.
            if offset + 1 >= msg.len() {
                bail!("dns compression pointer truncated");
            }
            return Ok(offset + 2);
        }
        offset = offset
            .checked_add(1 + len as usize)
            .ok_or_else(|| anyhow::anyhow!("dns label length overflow"))?;
        jumps += 1;
        if jumps > 128 {
            bail!("dns name too long / loop");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn query_over_device(_host: &str, _server: IpAddr, _dev: &str) -> anyhow::Result<Vec<IpAddr>> {
    bail!("dns-over-tun requires Linux SO_BINDTODEVICE");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_ip_literals() {
        assert!(is_ip_literal("203.0.113.5"));
        assert!(is_ip_literal("::1"));
        assert!(!is_ip_literal("example.com"));
    }

    #[test]
    fn build_query_is_well_formed() {
        let q = build_query("example.com", QTYPE_A);
        // header(12) + name(\7example\3com\0 = 13) + qtype(2) + qclass(2) = 29
        assert_eq!(q.len(), 12 + 13 + 4);
        assert_eq!(&q[..2], &[0x12, 0x34]); // id
        assert_eq!(u16::from_be_bytes([q[4], q[5]]), 1); // QDCOUNT
        // last 4 bytes: qtype=A, qclass=IN
        assert_eq!(&q[q.len() - 4..], &[0x00, 0x01, 0x00, 0x01]);
    }

    #[test]
    fn parses_a_record_from_synthetic_response() {
        // Synthesize a response: header + 1 question (example.com A) + 1 answer
        // (A record → 93.184.216.34).
        let mut msg = Vec::new();
        msg.extend_from_slice(&[0x12, 0x34]); // id
        msg.extend_from_slice(&[0x81, 0x80]); // response, RD, RA
        msg.extend_from_slice(&[0x00, 0x01]); // QDCOUNT
        msg.extend_from_slice(&[0x00, 0x01]); // ANCOUNT
        msg.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        // question: \7example\3com0 + A + IN
        msg.extend_from_slice(b"\x07example\x03com\x00");
        msg.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
        // answer: compressed name pointer to offset 12, type A, class IN, ttl, rdlen 4
        msg.extend_from_slice(&[0xc0, 0x0c]);
        msg.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // type A, class IN
        msg.extend_from_slice(&[0x00, 0x00, 0x01, 0x2c]); // ttl 300
        msg.extend_from_slice(&[0x00, 0x04]); // rdlen
        msg.extend_from_slice(&[93, 184, 216, 34]); // rdata

        let ips = parse_answers(&msg, QTYPE_A).unwrap();
        assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]);
    }
}
