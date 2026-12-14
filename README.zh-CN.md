<div align="center">
  <img src="assets/vespero-mark.svg" width="104" alt="Véspero 标志">
  <h1>Véspero</h1>
  <p><em>Una luz. Todos los rumbos.</em><br><sub>一束光，照向所有方向。</sub></p>
  <p><strong>藏在一个安静、稳定的代理端点之后，自托管、可插拔的多出口控制器。</strong></p>
  <p>
    <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-CE412B?style=flat-square&logo=rust&logoColor=white">
    <img alt="Tokio" src="https://img.shields.io/badge/Tokio-async-3A6EA5?style=flat-square&logo=rust&logoColor=white">
    <img alt="Axum" src="https://img.shields.io/badge/Axum-0.8-6F5BD3?style=flat-square&logo=rust&logoColor=white">
    <img alt="React 19" src="https://img.shields.io/badge/React-19-087EA4?style=flat-square&logo=react&logoColor=white">
    <img alt="TypeScript 5" src="https://img.shields.io/badge/TypeScript-5-3178C6?style=flat-square&logo=typescript&logoColor=white">
    <img alt="OpenAPI 3.1" src="https://img.shields.io/badge/OpenAPI-3.1-6BA539?style=flat-square&logo=openapiinitiative&logoColor=white">
    <img alt="Linux" src="https://img.shields.io/badge/Linux-first-FCC624?style=flat-square&logo=linux&logoColor=111111">
    <img alt="Windows" src="https://img.shields.io/badge/Windows-supported-0078D4?style=flat-square&logo=windows11&logoColor=white">
    <a href="https://github.com/tianrking/Vespero/actions/workflows/deb.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/tianrking/Vespero/deb.yml?branch=main&style=flat-square&label=CI&labelColor=082831"></a>
  </p>
  <p>
    <a href="README.md">English</a> ·
    <a href="README.es.md">Español</a> ·
    <strong>简体中文</strong>
  </p>
</div>

> 连接留在原处，只有地平线移动。

Véspero 位于你已经信任的代理与更远处的网络之间。客户端始终使用同一个 HTTP/SOCKS5 地址；网页或 API 决定**新的 TCP 连接**从哪里离开——宿主机网络、VPNGate 隧道，或受国家约束的 Tor 线路。

它是一层出口控制面，不是另一种客户端协议；它不承诺匿名，也不重新实现 Tor 或 OpenVPN。

<p align="center">
  <img src="assets/screenshots/control-deck.png" alt="Véspero 控制台，当前出口为 Tor" width="100%">
  <br><sub>一个稳定入口，三类远方。当前 Provider 与真实出口 IP 始终清晰可见。</sub>
</p>

## 一个地址，许多远方

| 留在原处的 | 可以改变的 |
| --- | --- |
| 客户端配置 | 出口 Provider |
| `127.0.0.1:19080` relay | Direct、VPNGate 或 Tor |
| HTTP/SOCKS5 契约 | 国家、节点与路由策略 |
| 已经建立的连接 | 之后的新连接 |
| 自动化接口 | 接口背后的实际路径 |

切换是克制的：已有连接继续使用自己持有的 socket，自然走完；切换之后接收的新连接才进入新路线。如果所选 Provider 无法就绪，Véspero 会关闭新连接，而不是悄悄从 Direct 泄漏出去。

## 已经真实可用

- 一个固定的 HTTP/SOCKS5 TCP relay，支持可选的用户名/密码和连接数上限。
- 在 Direct、VPNGate 与受管理的 client-only Tor 进程之间实时切换。
- 一套精致的网页控制台：Provider 身份、国家选择、出口 IP、健康状态、过滤、策略与事件历史一目了然。
- 类型完整的 OpenAPI 3.1 控制面，内置 Swagger UI，适合人、脚本与 Agent。
- VPNGate 目录刷新、并发探测、收藏、国家/IP 类型策略、失败黑名单、watchdog 故障转移与隧道内 DNS。
- Debian 包、systemd 集成、Windows 分发包，以及对已有 `VGL_*` 部署的兼容。

## 一眼看懂这条路

```mermaid
flowchart LR
    Client["无需改变的客户端"] --> Front["sing-box · Mihomo · Hysteria 2<br/>浏览器 · Agent"]
    Front -->|"HTTP / SOCKS5"| Relay["Véspero relay<br/>127.0.0.1:19080"]

    Console["网页控制台"] --> Control["出口控制器"]
    API["OpenAPI 3.1"] --> Control
    Control -. "原子化选择路线" .-> Relay

    Relay --> Choice{"新连接要去往<br/>哪一条路线"}
    Choice --> Direct["Direct<br/>宿主机网络"]
    Choice --> VPN["VPNGate<br/>绑定的 OpenVPN 接口"]
    Choice --> Tor["Tor<br/>本地上游 SOCKS"]

    classDef core fill:#082f36,stroke:#45d5c1,color:#f6fffd,stroke-width:2px;
    classDef control fill:#e9faf6,stroke:#159b8c,color:#082f36;
    classDef provider fill:#fffaf0,stroke:#ff8e72,color:#34251e;
    class Relay core;
    class Console,API,Control control;
    class Direct,VPN,Tor provider;
```

数据路径与控制路径彼此分离。Hysteria 2、sing-box、Mihomo 继续负责面向客户端的传输；Véspero 只接管它们本地上游之后的出口选择。

## Provider

| Provider | 网页身份 | 选择方式 | 运行路径 |
| --- | --- | --- | --- |
| Direct | `LOCAL` | 一键切换 | 宿主机网络 |
| VPNGate | `COMMUNITY` | 节点、国家、收藏或自动策略 | 受管理的 OpenVPN 进程与绑定接口的 socket |
| Tor | `NETWORK · TCP` | 自动或 ISO 国家代码 | 受管理的 client-only Tor 与 SOCKS5 链接 |

它们最终都收敛到一个很小的内部模型：`Direct`、`Interface` 或 `SOCKS5 upstream`。未来的新 Provider 只需接入这里；客户端和稳定 relay 无须学习任何新概念。

<p align="center">
  <img src="assets/screenshots/route-catalog.png" alt="VPNGate 路由目录、筛选器、策略和事件日志" width="100%">
  <br><sub>实时节点目录、明确的来源身份、可读的策略，以及每一次切换留下的轨迹。</sub>
</p>

## 快速开始

Linux 是完整目标平台，因为 VPNGate 的隔离依赖 `SO_BINDTODEVICE` 与策略路由；Direct 与 Tor 同样可以在 Windows 上使用。

从源码构建需要 Rust、Node.js 22+、OpenVPN 与 Tor。

```bash
git clone https://github.com/tianrking/Vespero.git
cd Vespero
sudo bash scripts/install.sh
```

安装器会构建网页与控制器、安装 `vespero.service`，并把随机生成的控制密码保存到仅 root 可读的 `/etc/default/vespero`。

让控制面继续监听本地，通过 SSH 打开它：

```bash
ssh -L 18081:127.0.0.1:18081 root@你的VPS
```

| 服务面 | 默认地址 |
| --- | --- |
| 网页控制台 | `http://127.0.0.1:18081` |
| Swagger UI | `http://127.0.0.1:18081/docs` |
| OpenAPI 文档 | `http://127.0.0.1:18081/openapi.json` |
| 稳定 relay | `socks5://127.0.0.1:19080` 或 `http://127.0.0.1:19080` |
| 服务 | `vespero.service` |
| 配置 | `/etc/default/vespero` |

不要把没有认证的 relay 暴露到公网。如果需要公开控制台，继续让 Véspero 监听 loopback，再用你已有的反向代理终止 HTTPS。

## 放在现有入口之后

用户仍然连接原来的传输协议；变化只发生在服务器侧——它的上游代理指向 Véspero。

<details>
<summary><strong>Hysteria 2 服务端</strong></summary>

```yaml
outbounds:
  - name: vespero
    type: socks5
    socks5:
      addr: 127.0.0.1:19080

# Véspero relay 目前承载 TCP；Hysteria 自身仍使用 QUIC/UDP 传输。
disableUDP: true
```

</details>

<details>
<summary><strong>sing-box outbound</strong></summary>

```json
{
  "type": "socks",
  "tag": "vespero",
  "server": "127.0.0.1",
  "server_port": 19080
}
```

</details>

<details>
<summary><strong>Mihomo proxy</strong></summary>

```yaml
proxies:
  - name: vespero
    type: socks5
    server: 127.0.0.1
    port: 19080
```

</details>

## 用网页控制，也用代码控制

受保护的接口使用 `Authorization: Bearer <password>` 传递控制密码。`VESPERO_TOKEN` 只是为了兼容而保留的内部环境变量名；控制台用户看到和输入的都是密码。

```bash
PASSWORD="$(sudo sed -n 's/^VESPERO_TOKEN=//p' /etc/default/vespero)"

# 查看已安装的 Provider 及其能力
curl -H "Authorization: Bearer $PASSWORD" \
  http://127.0.0.1:18081/api/providers

# 让之后的新连接使用德国 Tor 出口
curl -X POST \
  -H "Authorization: Bearer $PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"provider":"tor","country":"DE"}' \
  http://127.0.0.1:18081/api/egress/select
```

内置 Swagger UI 可以完成认证、查看 schema，并直接执行全部控制接口，不需要再安装调试工具。

<p align="center">
  <img src="assets/screenshots/api-console.png" alt="Véspero OpenAPI 3.1 Swagger 控制台" width="100%">
  <br><sub>同一个控制面，人可以读，脚本和 Agent 也可以读。</sub>
</p>

## 配置

重要的默认值刻意保持私有：

| 变量 | 默认值 | 用途 |
| --- | --- | --- |
| `VESPERO_CONTROL` | `127.0.0.1:18081` | 网页与 API 监听地址 |
| `VESPERO_RELAY` | `127.0.0.1:19080` | 固定 HTTP/SOCKS5 relay |
| `VESPERO_TOKEN` | 安装时生成 | 控制密码；兼容名称 |
| `VESPERO_TUN` | `vespero0` | VPNGate OpenVPN 接口 |
| `VESPERO_TOR_CMD` | `tor` | Tor 可执行文件 |
| `VESPERO_TOR_SOCKS` | `127.0.0.1:19050` | 受管理的 Tor SOCKS 端口 |
| `VESPERO_RELAY_USER` / `VESPERO_RELAY_PASS` | 空 | 可选 relay 认证 |

完整配置见 [`packaging/default.env`](packaging/default.env)。`VESPERO_*` 优先生效；迁移期间仍可读取旧的 `VGL_*` 名称。

## 诚实的边界

- relay 目前承载 TCP。支持 UDP 的入口协议需要关闭代理 UDP，或在 Véspero 之外处理。
- Tor 国家选择约束的是线路，不会提供永久或独享 IP；某些国家可能没有可用出口。
- VPNGate 是持续变化的志愿者网络，在线状态、所有者、性能与可信度都会改变。
- Véspero 始终显示 Provider 类型，因为出口只是一条路线，而不是匿名承诺。
- 不安全的应用行为不会因为换了一条出口而变得安全。

## 构建的不只是二进制，也是信心

```bash
python3 scripts/check-readmes.py
cargo fmt -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

cd web
npm ci
npm run build
```

CI 会在 Ubuntu 与 Windows 上重复验证，构建 Debian 和 Windows 分发包，在干净目标环境中完成安装，检查认证与内置 OpenAPI 控制台；只有整套矩阵通过，才会发布构建产物。

Linux 的真实 Provider 测试还能通过同一个 relay 依次验证 Direct、Tor、指定国家 Tor、VPNGate，并最终恢复原路线：

```bash
sudo VESPERO_E2E_FULL=1 ./scripts/e2e-linux.sh
```

已安装的 Linux 网关还有一套更严格、会实际切换线路的发布验收。它会检查在线抢占、取消、进程与 TUN 清理、两种中继协议，以及配置存在时完整的 Hysteria2 链路；无论成功或失败，退出时都会恢复 Direct：

```bash
sudo VESPERO_REQUIRE_HYSTERIA=on ./scripts/live-ubuntu-check.sh
```

架构细节与 Provider 扩展规则见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)，下一步计划见 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

---

<div align="center">
  <em>Véspero 不要求客户端迁徙。<br>它改变连接之外的天空。</em>
</div>

## Windows、macOS 和 Linux 独立代理

Windows 运行 [vespero-local.cmd](vespero-local.cmd)，macOS 和 Linux 在 localproxy 目录运行 `go run ./build` 后启动 `../target/vespero-local`。[构建与浏览器使用说明](localproxy/README.md)。

### 同时使用原控制台和独立代理

在仓库根目录启动原 Rust 服务和独立代理两个进程。Windows 首次使用需先构建 web 前端和 Rust 服务。构建后在两个终端分别运行 `target\debug\vespero.exe` 和 `vespero-local.cmd`。

- 打开 http://127.0.0.1:18081/ 查看原控制台。原 Direct、VPNGate 和 Tor 控件管理 19080 转发端口，原 VPNGate 路由功能仍依赖 Linux 环境。
- 浏览器设置 HTTP 代理 127.0.0.1:8888，在原控制台「独立 HTTP 代理」面板选择节点。建议让 127.0.0.1 绕过浏览器代理以访问 18081。
- 原控制台仅在绑定回环地址时提供独立代理管理接口。也可以访问 http://127.0.0.1:8888/ 单独操作。
