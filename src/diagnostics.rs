//! P2-3: structured diagnosis + self-heal.
//!
//! Instead of surfacing raw error strings, failures are categorized into a
//! code/tagged `Diagnosis` (mirroring aimili's error-code families, in Chinese
//! for the UI) with an actionable hint. `check_and_fix_dns` can self-heal a
//! broken `/etc/resolv.conf` when the host network is up but resolution fails.

use std::net::{SocketAddr, TcpListener};

use crate::model::Diagnosis;

/// Inspect the local environment for obstructions that would prevent the relay
/// or tunnel from working. Returns the first problem found, if any. The
/// tun/rp_filter/port checks are Linux-specific.
pub fn diagnose_local_obstructions(relay_addr: SocketAddr) -> Option<Diagnosis> {
    if !std::path::Path::new("/dev/net/tun").exists() {
        return Some(Diagnosis {
            code: 3009,
            tag: "ERR_TUN_DEV_NOT_FOUND".into(),
            message: "找不到 /dev/net/tun 设备节点".into(),
            hint: "内核未加载 tun 模块,或 LXC/OpenVZ 容器未开启 TUN。可尝试 modprobe tun,或在 VPS 控制面板开启 TUN/TAP。".into(),
        });
    }
    if let Ok(val) = std::fs::read_to_string("/proc/sys/net/ipv4/conf/all/rp_filter")
        && val.trim() == "1"
    {
        return Some(Diagnosis {
            code: 3008,
            tag: "ERR_ROUTE_RP_FILTER_STRICT".into(),
            message: "系统启用了严格反向路径过滤 (rp_filter=1)".into(),
            hint: "策略路由下经 tun 的回包会被静默丢弃。设 net.ipv4.conf.all.rp_filter=2(连接成功时本服务会尝试自动设置)。".into(),
        });
    }
    if port_in_use(relay_addr) {
        return Some(Diagnosis {
            code: 3005,
            tag: "ERR_PORT_IN_USE".into(),
            message: format!("本地中继端口 {} 已被占用", relay_addr.port()),
            hint: format!(
                "其他进程已占用 {}。用 `lsof -i :{}` 检查占用,或修改 VESPERO_RELAY。",
                relay_addr.port(),
                relay_addr.port()
            ),
        });
    }
    None
}

fn port_in_use(addr: SocketAddr) -> bool {
    // Binding succeeds only if the port is free; an Ok means *we* could grab it,
    // so a failure indicates it is already in use (by our own relay or another
    // process). We only treat EADDRINUSE-class failures as "in use".
    match TcpListener::bind(addr) {
        Ok(_) => false,
        Err(err) => matches!(err.kind(), std::io::ErrorKind::AddrInUse),
    }
}

/// Categorize a VPNGate catalog fetch failure from its error text.
pub fn diagnose_api_failure(err: &anyhow::Error) -> Diagnosis {
    let lower = err.to_string().to_ascii_lowercase();
    let (code, tag, message, hint) = if lower.contains("dns")
        || lower.contains("resolve")
        || lower.contains("name resolution")
        || lower.contains("lookup address")
        || lower.contains("name or service not known")
    {
        (
            1007,
            "ERR_API_DOMAIN_BLOCKED",
            "解析 VPNGate API 域名失败".into(),
            "其他域名解析正常时,通常是该官方域名遭 DNS 污染或防火墙拦截。可配置 VESPERO_UPSTREAM_PROXY 经上游代理拉取。".into(),
        )
    } else if lower.contains("timeout") || lower.contains("timed out") {
        (
            1008,
            "ERR_API_IP_BLOCKED_OR_DOWN",
            "连接 VPNGate API 超时".into(),
            "外部网络通畅但无法连到 API 服务器,可能是 IP 被 GFW/防火墙阻断,或官方服务器宕机。"
                .into(),
        )
    } else if lower.contains("empty list") || lower.contains("did not contain") {
        (
            1010,
            "ERR_API_EMPTY",
            "VPNGate 目录返回为空".into(),
            "上游目录暂时无可用节点,稍后重试,或经 VESPERO_UPSTREAM_PROXY 重试。".into(),
        )
    } else {
        (
            1009,
            "ERR_API_FETCH_FAILED",
            "拉取 VPNGate 目录失败".into(),
            "检查 VPS 出网、DNS,或配置 VESPERO_UPSTREAM_PROXY。".into(),
        )
    };
    Diagnosis {
        code,
        tag: tag.into(),
        message,
        hint,
    }
}

/// Categorize an OpenVPN failure from the tail of its stdout log.
pub fn diagnose_openvpn_failure(log_tail: &str) -> Diagnosis {
    let lower = log_tail.to_ascii_lowercase();
    let (code, tag, message, hint) = if lower.contains("command not found")
        || lower.contains("no such file or directory")
    {
        (
            2001,
            "ERR_OVPN_CMD_NOT_FOUND",
            "未找到 openvpn 命令".into(),
            "系统未安装 OpenVPN,或 PATH 不正确。安装:apt-get install -y openvpn。".into(),
        )
    } else if lower.contains("device or resource busy")
        || lower.contains("tunsetiff") && lower.contains("busy")
    {
        (
            2011,
            "ERR_OVPN_TUN_BUSY",
            "虚拟网卡正在被上一条连接占用".into(),
            "Véspero 会终止并回收上一条 OpenVPN 任务后再重试。若仍然出现，请检查是否有外部程序使用同名 TUN 设备。".into(),
        )
    } else if lower.contains("cannot allocate tun")
        || lower.contains("cannot open tun")
        || lower.contains("cannot ioctl")
        || lower.contains("dev/net/tun")
        || lower.contains("operation not permitted")
    {
        (
            2009,
            "ERR_OVPN_TUN_NOT_AVAILABLE",
            "无法创建或访问虚拟网卡 (TUN)".into(),
            "缺少 tun 模块、容器未授予网卡权限、/dev/net/tun 权限不足,或未以 root 运行。Docker 需 --cap-add=NET_ADMIN --device=/dev/net/tun。".into(),
        )
    } else if lower.contains("auth_failed") || lower.contains("authentication failed") {
        (
            2005,
            "ERR_OVPN_AUTH_FAILED",
            "OpenVPN 身份验证失败".into(),
            "节点配置的凭据不正确,或该免费节点已失效/限制连接。".into(),
        )
    } else if lower.contains("cannot resolve host") || lower.contains("resolve: host name") {
        (
            2003,
            "ERR_OVPN_DNS_RESOLVE",
            "节点服务器域名解析失败".into(),
            "本地 DNS 异常,或节点域名已失效。".into(),
        )
    } else if lower.contains("tls key negotiation failed") || lower.contains("tls handshake failed")
    {
        (
            2006,
            "ERR_OVPN_TLS_BLOCKED",
            "OpenVPN TLS 握手失败".into(),
            "链路丢包严重,或 OpenVPN 协议流量被深度包检测拦截。".into(),
        )
    } else if lower.contains("connection refused") {
        (
            2004,
            "ERR_OVPN_NODE_UNREACHABLE",
            "节点连接被拒绝".into(),
            "目标服务器未在端口监听或主动拒绝。".into(),
        )
    } else if lower.contains("timed out") || lower.contains("timeout") {
        (
            2004,
            "ERR_OVPN_NODE_UNREACHABLE",
            "节点连接超时".into(),
            "远程节点关机、出站被防火墙拦截,或目的 IP:端口被屏蔽。".into(),
        )
    } else {
        (
            2010,
            "ERR_OVPN_UNKNOWN",
            "OpenVPN 其他运行时异常".into(),
            "握手期间发生其他协议错误,详见日志尾部。".into(),
        )
    };
    Diagnosis {
        code,
        tag: tag.into(),
        message,
        hint,
    }
}

/// If the host can reach the public internet but cannot resolve names, append
/// public resolvers to /etc/resolv.conf. Best-effort; never fails the caller.
pub async fn check_and_fix_dns() -> anyhow::Result<()> {
    let reachable = tokio::task::spawn_blocking(|| {
        // UDP "connect" to public DNS just to confirm outbound network.
        use std::net::UdpSocket;
        UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.connect("8.8.8.8:53")?;
                s.send(&[0])?;
                Ok(())
            })
            .is_ok()
    })
    .await
    .unwrap_or(false);

    if !reachable {
        return Ok(());
    }

    let broken = tokio::task::spawn_blocking(|| {
        use std::net::ToSocketAddrs;
        "www.vpngate.net:443".to_socket_addrs().is_err()
    })
    .await
    .unwrap_or(false);

    if !broken {
        return Ok(());
    }

    let path = std::path::Path::new("/etc/resolv.conf");
    if let Ok(existing) = std::fs::read_to_string(path) {
        if existing.contains("nameserver 1.1.1.1") || existing.contains("nameserver 8.8.8.8") {
            return Ok(());
        }
        let mut content = existing;
        if !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str("nameserver 1.1.1.1\nnameserver 8.8.8.8\n");
        let _ = std::fs::write(path, content);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvpn_log_categorizes_auth_failure() {
        let d = diagnose_openvpn_failure("... AUTH_FAILED ...");
        assert_eq!(d.code, 2005);
        assert_eq!(d.tag, "ERR_OVPN_AUTH_FAILED");
    }

    #[test]
    fn openvpn_log_categorizes_tun_unavailable() {
        let d = diagnose_openvpn_failure("Cannot allocate tun dev");
        assert_eq!(d.code, 2009);
    }

    #[test]
    fn openvpn_log_categorizes_a_busy_managed_tun_separately() {
        let d = diagnose_openvpn_failure(
            "ERROR: Cannot ioctl TUNSETIFF vespero0: Device or resource busy (errno=16)",
        );
        assert_eq!(d.code, 2011);
        assert_eq!(d.tag, "ERR_OVPN_TUN_BUSY");
    }

    #[test]
    fn openvpn_log_unknown_falls_through() {
        let d = diagnose_openvpn_failure("something odd happened");
        assert_eq!(d.code, 2010);
    }

    #[test]
    fn api_failure_dns_branch() {
        let err = anyhow::anyhow!("failed to lookup address information: www.vpngate.net");
        let d = diagnose_api_failure(&err);
        assert_eq!(d.code, 1007);
        assert_eq!(d.tag, "ERR_API_DOMAIN_BLOCKED");
    }
}
