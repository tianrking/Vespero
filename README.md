<div align="center">
  <img src="assets/vespero-mark.svg" width="104" alt="Véspero mark">
  <h1>Véspero</h1>
  <p><em>Una luz. Todos los rumbos.</em><br><sub>One light. Every direction.</sub></p>
  <p><strong>A self-hosted, pluggable egress controller behind one quiet, stable proxy endpoint.</strong></p>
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
    <strong>English</strong> ·
    <a href="README.es.md">Español</a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

> The connection remains. Only the horizon moves.

Véspero sits between the proxy you already trust and the network beyond it. Your client keeps one HTTP/SOCKS5 address; the web console or API decides where **new TCP connections** leave—through the host, a VPNGate tunnel, or a country-constrained Tor circuit.

It is an egress control plane, not another client protocol. It does not claim anonymity, and it does not reimplement Tor or OpenVPN.

<p align="center">
  <img src="assets/screenshots/control-deck.png" alt="Véspero control deck showing Tor selected as the active egress" width="100%">
  <br><sub>One relay. Three kinds of horizon. The active provider and observed exit IP remain visible.</sub>
</p>

## One address, many horizons

| What stays still | What can move |
| --- | --- |
| Client configuration | Exit provider |
| `127.0.0.1:19080` relay | Direct, VPNGate, or Tor |
| HTTP/SOCKS5 contract | Country, node, and routing policy |
| Established connections | New connections only |
| Automation surface | The route behind it |

A switch is deliberately calm: existing connections finish on the socket they already own; connections accepted after the switch use the new route. If a selected provider cannot become ready, Véspero fails closed instead of silently leaking new traffic through Direct.

## What is already real

- One stable HTTP and SOCKS5 TCP relay with optional user/password authentication and a connection limit.
- Runtime switching between Direct, VPNGate, and a managed client-only Tor process.
- A polished web console for provider identity, country selection, exit-IP checks, route health, filters, policy, and event history.
- A typed OpenAPI 3.1 control surface with embedded Swagger UI for people, scripts, and agents.
- VPNGate catalog refresh, parallel probes, favorites, country/IP-type policy, blacklist TTL, watchdog failover, and tunnel-bound DNS.
- Debian packages, systemd integration, Windows bundles, and compatibility with existing `VGL_*` deployments.

## The route in one glance

```mermaid
flowchart LR
    Client["Unchanged client"] --> Front["sing-box · Mihomo · Hysteria 2<br/>browser · agent"]
    Front -->|"HTTP / SOCKS5"| Relay["Véspero relay<br/>127.0.0.1:19080"]

    Console["Web console"] --> Control["Egress controller"]
    API["OpenAPI 3.1"] --> Control
    Control -. "atomic route selection" .-> Relay

    Relay --> Choice{"Route for a<br/>new connection"}
    Choice --> Direct["Direct<br/>host network"]
    Choice --> VPN["VPNGate<br/>bound OpenVPN interface"]
    Choice --> Tor["Tor<br/>local SOCKS upstream"]

    classDef core fill:#082f36,stroke:#45d5c1,color:#f6fffd,stroke-width:2px;
    classDef control fill:#e9faf6,stroke:#159b8c,color:#082f36;
    classDef provider fill:#fffaf0,stroke:#ff8e72,color:#34251e;
    class Relay core;
    class Console,API,Control control;
    class Direct,VPN,Tor provider;
```

The data path and control path stay separate. Front ends such as Hysteria 2, sing-box, or Mihomo remain responsible for client-facing transport; Véspero owns the egress choice behind their local upstream.

## Providers

| Provider | Identity in the UI | How it is selected | Runtime path |
| --- | --- | --- | --- |
| Direct | `LOCAL` | One click | Host network |
| VPNGate | `COMMUNITY` | Node, country, favorites, or automatic policy | Managed OpenVPN process and interface-bound sockets |
| Tor | `NETWORK · TCP` | Automatic or ISO country code | Managed client-only Tor process and SOCKS5 chaining |

All providers converge on a small internal model—`Direct`, `Interface`, or `SOCKS5 upstream`. That is the extension seam for the next provider; clients and the stable relay do not have to learn anything new.

<p align="center">
  <img src="assets/screenshots/route-catalog.png" alt="VPNGate route catalog with filters, routing policy, and event log" width="100%">
  <br><sub>Live route inventory, visible provider provenance, deliberate policy, and a history of every transition.</sub>
</p>

## Quick start

Linux is the complete target because isolated VPNGate routing depends on `SO_BINDTODEVICE` and policy routing. Direct and Tor also work on Windows.

Build prerequisites: Rust, Node.js 22+, OpenVPN, and Tor.

```bash
git clone https://github.com/tianrking/Vespero.git
cd Vespero
sudo bash scripts/install.sh
```

The installer builds the console and controller, installs `vespero.service`, and generates a control password in the root-only `/etc/default/vespero` file.

Keep the control plane local and open it through SSH:

```bash
ssh -L 18081:127.0.0.1:18081 root@YOUR_VPS
```

| Surface | Default |
| --- | --- |
| Web console | `http://127.0.0.1:18081` |
| Swagger UI | `http://127.0.0.1:18081/docs` |
| OpenAPI document | `http://127.0.0.1:18081/openapi.json` |
| Stable relay | `socks5://127.0.0.1:19080` or `http://127.0.0.1:19080` |
| Service | `vespero.service` |
| Configuration | `/etc/default/vespero` |

Never expose an unauthenticated relay to the Internet. For a public control surface, keep Véspero on loopback and terminate HTTPS with the reverse proxy you already operate.

## Put Véspero behind your ingress

Your users keep connecting to the transport they already have. Only its server-side upstream points to Véspero.

<details>
<summary><strong>Hysteria 2 server</strong></summary>

```yaml
outbounds:
  - name: vespero
    type: socks5
    socks5:
      addr: 127.0.0.1:19080

# Véspero's relay is TCP-only today. Hysteria still uses QUIC/UDP as transport.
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

## Control it from the web—or from code

Protected endpoints receive the control password as `Authorization: Bearer <password>`. `VESPERO_TOKEN` remains the internal environment-variable name for compatibility; the person using the console simply sees a password.

```bash
PASSWORD="$(sudo sed -n 's/^VESPERO_TOKEN=//p' /etc/default/vespero)"

# Discover installed providers and their capabilities
curl -H "Authorization: Bearer $PASSWORD" \
  http://127.0.0.1:18081/api/providers

# Give every new connection a German Tor horizon
curl -X POST \
  -H "Authorization: Bearer $PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"provider":"tor","country":"DE"}' \
  http://127.0.0.1:18081/api/egress/select
```

The embedded Swagger UI can authorize, inspect schemas, and execute every control endpoint without installing another tool.

<p align="center">
  <img src="assets/screenshots/api-console.png" alt="Véspero OpenAPI 3.1 Swagger console" width="100%">
  <br><sub>The same control plane is legible to a person, a script, or an agent.</sub>
</p>

## Configuration

The important defaults are intentionally private:

| Variable | Default | Purpose |
| --- | --- | --- |
| `VESPERO_CONTROL` | `127.0.0.1:18081` | Web and API listener |
| `VESPERO_RELAY` | `127.0.0.1:19080` | Stable HTTP/SOCKS5 listener |
| `VESPERO_TOKEN` | Generated on install | Control password; compatibility name |
| `VESPERO_TUN` | `vespero0` | VPNGate OpenVPN interface |
| `VESPERO_TOR_CMD` | `tor` | Tor executable |
| `VESPERO_TOR_SOCKS` | `127.0.0.1:19050` | Managed Tor SOCKS port |
| `VESPERO_RELAY_USER` / `VESPERO_RELAY_PASS` | Empty | Optional relay authentication |

See [`packaging/default.env`](packaging/default.env) for the complete set. `VESPERO_*` values take precedence; legacy `VGL_*` names remain readable during migration.

## Honest boundaries

- The relay currently carries TCP. UDP-capable ingress protocols must disable proxied UDP or handle it outside Véspero.
- Tor country selection is a circuit constraint, not a permanent or dedicated IP, and some countries may have no usable exits.
- VPNGate is a live volunteer network. Availability, ownership, performance, and trust change over time.
- Véspero exposes provider identity precisely because an exit is a route—not a promise of anonymity.
- Unsafe application behavior remains unsafe regardless of which provider is selected.

## Build confidence, not just binaries

```bash
python3 scripts/check-readmes.py
cargo fmt -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

cd web
npm ci
npm run build
```

CI repeats the work across Ubuntu and Windows, builds Debian and Windows packages, installs them in clean target environments, verifies authentication and the embedded OpenAPI console, and publishes artifacts only after the matrix is green.

The Linux live-provider test can also exercise Direct, Tor, country-constrained Tor, VPNGate, and restoration through the real relay:

```bash
sudo VESPERO_E2E_FULL=1 ./scripts/e2e-linux.sh
```

An installed Linux gateway has a stricter, disruptive release acceptance test. It verifies live preemption, cancellation, process/TUN cleanup, both relay protocols, and—when configured—the complete Hysteria2 path. It always restores Direct on exit:

```bash
sudo VESPERO_REQUIRE_HYSTERIA=on ./scripts/live-ubuntu-check.sh
```

Architecture details and provider extension rules live in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md); the next deliberate steps live in [`docs/ROADMAP.md`](docs/ROADMAP.md).

---

<div align="center">
  <em>Véspero does not ask the client to move.<br>It changes the sky beyond the connection.</em>
</div>
