use std::{
    io,
    net::{IpAddr, SocketAddr, TcpStream as StdTcpStream},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use base64::Engine;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};
use tracing::{debug, info, warn};

use crate::egress::{EgressRoute, SharedEgressRoute};

/// P1-2: optional credentials for the local relay (SOCKS5 user/pass and HTTP
/// Basic). When both fields are present the relay requires authentication.
#[derive(Clone, Debug, Default)]
pub struct RelayAuth {
    pub user: Option<String>,
    pub pass: Option<String>,
}

impl RelayAuth {
    pub fn enabled(&self) -> bool {
        self.user.is_some() && self.pass.is_some()
    }
}

/// Everything the relay needs that is derived from the host config.
#[derive(Clone)]
pub struct RelayOpts {
    pub egress_route: SharedEgressRoute,
    pub auth: RelayAuth,
    pub max_conns: usize,
}

pub async fn serve_relay(addr: SocketAddr, opts: RelayOpts) -> anyhow::Result<()> {
    let opts = Arc::new(opts);
    let listener = TcpListener::bind(addr).await?;
    let semaphore = Arc::new(Semaphore::new(opts.max_conns.max(1)));
    info!(
        "Véspero TCP relay listening on {addr}, auth={}, max_conns={}",
        opts.auth.enabled(),
        opts.max_conns
    );

    loop {
        let (client, peer) = listener.accept().await?;
        // P2-4: cap concurrent relay connections. Reject (with a log line) when
        // at capacity rather than letting the box get overloaded.
        let permit = match semaphore.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                warn!(
                    "relay at capacity ({}, peer {peer}); rejecting connection",
                    opts.max_conns
                );
                continue;
            }
        };
        let opts = opts.clone();
        tokio::spawn(async move {
            if let Err(err) = handle_client(client, peer, &opts).await {
                debug!("proxy client {peer} ended: {err}");
            }
            drop(permit);
        });
    }
}

async fn handle_client(
    mut client: TcpStream,
    peer: SocketAddr,
    opts: &Arc<RelayOpts>,
) -> anyhow::Result<()> {
    let first = read_exact_vec(&mut client, 1).await?;
    if first[0] == 0x05 {
        handle_socks5(client, opts).await
    } else {
        handle_http(client, first[0], opts).await
    }
    .with_context(|| format!("client {peer}"))
}

async fn handle_socks5(mut client: TcpStream, opts: &Arc<RelayOpts>) -> anyhow::Result<()> {
    let methods_count = read_exact_vec(&mut client, 1).await?[0] as usize;
    let methods = read_exact_vec(&mut client, methods_count).await?;

    if opts.auth.enabled() {
        // P1-2: RFC 1929 username/password authentication.
        if !methods.contains(&0x02) {
            client.write_all(&[0x05, 0xff]).await?; // no acceptable methods
            bail!("socks5 client offered no supported auth method");
        }
        client.write_all(&[0x05, 0x02]).await?; // select username/password
        let version = read_exact_vec(&mut client, 1).await?[0];
        if version != 0x01 {
            client.write_all(&[0x01, 0x01]).await?;
            bail!("unsupported socks5 auth subnegotiation version");
        }
        let ulen = read_exact_vec(&mut client, 1).await?[0] as usize;
        let user = read_exact_vec(&mut client, ulen).await?;
        let plen = read_exact_vec(&mut client, 1).await?[0] as usize;
        let pass = read_exact_vec(&mut client, plen).await?;
        if !check_relay_credentials(&user, &pass, opts) {
            client.write_all(&[0x01, 0x01]).await?;
            bail!("socks5 authentication failed");
        }
        client.write_all(&[0x01, 0x00]).await?; // auth success
    } else {
        client.write_all(&[0x05, 0x00]).await?;
    }

    let head = read_exact_vec(&mut client, 4).await?;
    if head[0] != 0x05 || head[1] != 0x01 {
        client
            .write_all(&[0x05, 0x07, 0, 0x01, 0, 0, 0, 0, 0, 0])
            .await
            .ok();
        bail!("unsupported socks5 command");
    }

    let host = match head[3] {
        0x01 => {
            let raw = read_exact_vec(&mut client, 4).await?;
            IpAddr::from([raw[0], raw[1], raw[2], raw[3]]).to_string()
        }
        0x03 => {
            let len = read_exact_vec(&mut client, 1).await?[0] as usize;
            String::from_utf8_lossy(&read_exact_vec(&mut client, len).await?).to_string()
        }
        0x04 => {
            let raw = read_exact_vec(&mut client, 16).await?;
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(&raw);
            IpAddr::from(bytes).to_string()
        }
        _ => bail!("unsupported address type"),
    };
    let port_raw = read_exact_vec(&mut client, 2).await?;
    let port = u16::from_be_bytes([port_raw[0], port_raw[1]]);

    let mut upstream = match connect_via_egress(&host, port, opts).await {
        Ok(stream) => stream,
        Err(err) => {
            warn!("SOCKS5 connect {host}:{port} failed: {err}");
            client
                .write_all(&[0x05, 0x04, 0, 0x01, 0, 0, 0, 0, 0, 0])
                .await
                .ok();
            return Err(err);
        }
    };

    client
        .write_all(&[0x05, 0x00, 0, 0x01, 0, 0, 0, 0, 0, 0])
        .await?;
    copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

async fn handle_http(
    mut client: TcpStream,
    first: u8,
    opts: &Arc<RelayOpts>,
) -> anyhow::Result<()> {
    let header = read_http_header(&mut client, first).await?;
    let header_end = header
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|idx| idx + 4)
        .context("invalid HTTP proxy header")?;
    let (head, rest) = header.split_at(header_end);
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n").filter(|line| !line.is_empty());
    let request_line = lines.next().context("missing HTTP request line")?;
    let mut parts = request_line.splitn(3, ' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("HTTP/1.1");
    let headers: Vec<&str> = lines.collect();

    // P1-2: require HTTP Basic Proxy-Authorization when credentials are set.
    if opts.auth.enabled() && !http_basic_auth_ok(&headers, opts) {
        client
            .write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\n\
                  Proxy-Authenticate: Basic realm=\"vespero\"\r\n\
                  Content-Length: 0\r\n\r\n",
            )
            .await?;
        bail!("http proxy authentication failed");
    }

    if method.eq_ignore_ascii_case("CONNECT") {
        let (host, port) = split_host_port(target, 443)?;
        let mut upstream = connect_via_egress(&host, port, opts).await?;
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        if !rest.is_empty() {
            upstream.write_all(rest).await?;
        }
        copy_bidirectional(&mut client, &mut upstream).await?;
        return Ok(());
    }

    let (host, port, path) = parse_http_target(target, &headers)?;
    let mut upstream = connect_via_egress(&host, port, opts).await?;
    let mut request = format!("{method} {path} {version}\r\n");
    for line in headers {
        let lower = line.to_ascii_lowercase();
        if !lower.starts_with("proxy-connection:")
            && !lower.starts_with("connection:")
            && !lower.starts_with("proxy-authorization:")
        {
            request.push_str(line);
            request.push_str("\r\n");
        }
    }
    request.push_str("Connection: close\r\n\r\n");
    upstream.write_all(request.as_bytes()).await?;
    if !rest.is_empty() {
        upstream.write_all(rest).await?;
    }
    copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

async fn read_exact_vec(stream: &mut TcpStream, len: usize) -> anyhow::Result<Vec<u8>> {
    let mut buf = vec![0; len];
    stream.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn read_http_header(stream: &mut TcpStream, first: u8) -> anyhow::Result<Vec<u8>> {
    let mut data = vec![first];
    let mut buf = [0u8; 4096];
    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if data.len() > 64 * 1024 {
            bail!("HTTP header too large");
        }
    }
    Ok(data)
}

fn parse_http_target(target: &str, headers: &[&str]) -> anyhow::Result<(String, u16, String)> {
    if target.starts_with("http://") || target.starts_with("https://") {
        let uri: http::Uri = target.parse()?;
        let scheme = uri.scheme_str().unwrap_or("http");
        let authority = uri.authority().context("missing URI authority")?.as_str();
        let (host, port) = split_host_port(authority, if scheme == "https" { 443 } else { 80 })?;
        let path = uri
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
            .unwrap_or_else(|| "/".to_string());
        return Ok((host, port, path));
    }

    let host_header = headers
        .iter()
        .find_map(|line| {
            line.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("host"))
        })
        .map(|(_, v)| v.trim())
        .context("missing Host header")?;
    let (host, port) = split_host_port(host_header, 80)?;
    Ok((host, port, target.to_string()))
}

fn split_host_port(value: &str, default_port: u16) -> anyhow::Result<(String, u16)> {
    if let Some(stripped) = value.strip_prefix('[') {
        let end = stripped.find(']').context("invalid IPv6 host")?;
        let host = stripped[..end].to_string();
        let rest = &stripped[end + 1..];
        let port = rest
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .unwrap_or(default_port);
        return Ok((host, port));
    }
    if let Some((host, port)) = value.rsplit_once(':')
        && let Ok(port) = port.parse()
    {
        return Ok((host.to_string(), port));
    }
    Ok((value.to_string(), default_port))
}

/// P1-2: constant-time comparison of SOCKS5 user/pass credentials to avoid
/// timing oracles on the relay auth path.
fn check_relay_credentials(user: &[u8], pass: &[u8], opts: &RelayOpts) -> bool {
    use subtle::ConstantTimeEq;
    let expected_user = opts.auth.user.as_deref().unwrap_or_default();
    let expected_pass = opts.auth.pass.as_deref().unwrap_or_default();
    let user_ok: bool = user.ct_eq(expected_user.as_bytes()).into();
    let pass_ok: bool = pass.ct_eq(expected_pass.as_bytes()).into();
    user_ok && pass_ok
}

/// P1-2: validate an HTTP `Proxy-Authorization: Basic <b64>` header in constant
/// time against the configured credentials.
fn http_basic_auth_ok(headers: &[&str], opts: &RelayOpts) -> bool {
    use subtle::ConstantTimeEq;
    let expected_user = opts.auth.user.as_deref().unwrap_or_default();
    let expected_pass = opts.auth.pass.as_deref().unwrap_or_default();
    let expected_b64 = base64::engine::general_purpose::STANDARD
        .encode(format!("{}:{expected_pass}", expected_user).as_bytes());
    for line in headers {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("proxy-authorization")
        {
            let value = value.trim();
            let token = value
                .strip_prefix("Basic ")
                .or_else(|| value.strip_prefix("basic "))
                .map(str::trim);
            if let Some(token) = token {
                let ok: bool = token.as_bytes().ct_eq(expected_b64.as_bytes()).into();
                return ok;
            }
        }
    }
    false
}

async fn connect_via_egress(
    host: &str,
    port: u16,
    opts: &Arc<RelayOpts>,
) -> anyhow::Result<TcpStream> {
    let route = opts.egress_route.read().await.clone();
    match route {
        EgressRoute::Direct => Ok(TcpStream::connect((host, port)).await?),
        EgressRoute::Interface {
            device,
            dns_over_tunnel,
            dns_server,
        } => {
            let host = host.to_string();
            let std_stream = tokio::task::spawn_blocking(move || {
                connect_blocking(&host, port, &device, dns_over_tunnel, &dns_server)
            })
            .await??;
            std_stream.set_nonblocking(true)?;
            Ok(TcpStream::from_std(std_stream)?)
        }
        EgressRoute::Socks5 { server } => connect_via_socks5(server, host, port).await,
        EgressRoute::Blocked { reason } => bail!("egress is not ready: {reason}"),
    }
}

async fn connect_via_socks5(
    server: SocketAddr,
    host: &str,
    port: u16,
) -> anyhow::Result<TcpStream> {
    let mut stream = TcpStream::connect(server)
        .await
        .with_context(|| format!("connect to upstream SOCKS5 at {server}"))?;
    stream.write_all(&[0x05, 0x01, 0x00]).await?;
    let method = read_exact_vec(&mut stream, 2).await?;
    if method != [0x05, 0x00] {
        bail!("upstream SOCKS5 rejected no-auth negotiation");
    }

    let host_bytes = host.as_bytes();
    if host_bytes.len() > u8::MAX as usize {
        bail!("target hostname is too long for SOCKS5");
    }
    let mut request = Vec::with_capacity(host_bytes.len() + 7);
    request.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    request.extend_from_slice(host_bytes);
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;

    let reply = read_exact_vec(&mut stream, 4).await?;
    if reply[0] != 0x05 || reply[1] != 0x00 {
        bail!(
            "upstream SOCKS5 connect failed with code 0x{:02x}",
            reply[1]
        );
    }
    let address_len = match reply[3] {
        0x01 => 4,
        0x03 => read_exact_vec(&mut stream, 1).await?[0] as usize,
        0x04 => 16,
        other => bail!("upstream SOCKS5 returned address type 0x{other:02x}"),
    };
    let _ = read_exact_vec(&mut stream, address_len + 2).await?;
    Ok(stream)
}

fn connect_blocking(
    host: &str,
    port: u16,
    dev: &str,
    dns_over_tun: bool,
    dns_server: &str,
) -> anyhow::Result<StdTcpStream> {
    let addrs = crate::dns::resolve_target(host, port, dev, dns_over_tun, dns_server)?;
    let mut last_err: Option<anyhow::Error> = None;
    for addr in addrs {
        match connect_addr(addr, dev) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no address resolved for {host}:{port}")))
}

fn connect_addr(addr: SocketAddr, dev: &str) -> anyhow::Result<StdTcpStream> {
    let domain = socket2::Domain::for_address(addr);
    let socket = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    socket.set_read_timeout(Some(Duration::from_secs(20))).ok();
    socket.set_write_timeout(Some(Duration::from_secs(20))).ok();
    bind_to_device(&socket, dev)?;
    socket.connect_timeout(&addr.into(), Duration::from_secs(20))?;
    Ok(socket.into())
}

#[cfg(target_os = "linux")]
pub(crate) fn bind_to_device(socket: &socket2::Socket, dev: &str) -> io::Result<()> {
    use std::{ffi::CString, os::fd::AsRawFd};

    if dev.is_empty() {
        return Ok(());
    }
    let dev = CString::new(dev)?;
    let bytes = dev.as_bytes_with_nul();
    // SAFETY: the file descriptor is owned by `socket`, the option buffer points to a
    // NUL-terminated interface name that remains alive for the syscall, and the length
    // matches the provided buffer.
    let rc = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            bytes.as_ptr().cast(),
            bytes.len() as libc::socklen_t,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn bind_to_device(_socket: &socket2::Socket, dev: &str) -> io::Result<()> {
    if !dev.is_empty() {
        warn!("SO_BINDTODEVICE is Linux-only; outbound device {dev} is ignored on this OS");
    }
    Ok(())
}
