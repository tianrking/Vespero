<div align="center">
  <img src="assets/vespero-mark.svg" width="116" alt="Véspero logo">
  <h1>Véspero</h1>
  <p><em>Una luz. Todos los rumbos.</em><br>One light. Every direction.</p>
  <p><strong>A self-hosted, pluggable egress controller behind one stable proxy endpoint.</strong></p>
  <p><a href="README.zh-CN.md">简体中文</a></p>
</div>

> The connection stays. The horizon changes.

Véspero gives sing-box, Mihomo, Hysteria2, mieru, browsers, and agents one local HTTP/SOCKS5 address. From its web console or API, you decide where **new connections** leave: the host network, a VPNGate tunnel, or a country-constrained Tor circuit.

It is an egress control plane—not an anonymity claim, not another client protocol, and not a full Tor implementation.

## The shape of it

```text
unchanged client
      │
      ▼
sing-box / Mihomo / Hysteria2 / browser / agent
      │  HTTP or SOCKS5
      ▼
127.0.0.1:19080  ── Véspero relay ──┬── Direct
                                    ├── VPNGate · OpenVPN tunnel
                                    └── Tor · local SOCKS client
                                             ▲
                              web console / API selects the route
```

The relay address never changes. A route switch applies to new TCP connections; established connections are allowed to finish on the route they started with.

## Providers today

| Provider | Type shown in UI | Selection | Implementation |
| --- | --- | --- | --- |
| Direct | `LOCAL` | one click | Host network, no extra upstream |
| VPNGate | `COMMUNITY` | node, country, favorites, automatic policy | Managed OpenVPN process + interface-bound relay sockets |
| Tor | `NETWORK · TCP` | automatic or ISO country code | One managed local Tor client + SOCKS5 chaining |

Providers converge on a small internal route model: `Direct`, `Interface`, or `SOCKS5 upstream`. That boundary is where future providers belong; the public relay and client configurations do not need to change.

## What is already real

- A fixed HTTP and SOCKS5 TCP relay, with optional authentication and a connection limit.
- Runtime switching among Direct, VPNGate, and Tor.
- A web control plane with explicit provider identities, active-route state, country selection, health checks, and event logs.
- A provider API suitable for scripts and agents.
- VPNGate catalog refresh, TCP/deep probes, favorites, country/IP-type policy, blacklist TTL, watchdog failover, and tunnel-bound DNS.
- Linux packages, systemd service files, Windows packaging, and legacy `VGL_*` configuration compatibility.

## Quick start from source

Linux is the complete target because VPNGate isolation uses `SO_BINDTODEVICE` and policy routing. Direct and Tor also work on Windows.

Prerequisites: Rust, Node.js 22+, OpenVPN, and Tor.

```bash
git clone https://github.com/tianrking/Vespero.git
cd Vespero
sudo bash scripts/install.sh
```

Then keep the control plane private and open it through SSH:

```bash
ssh -L 18081:127.0.0.1:18081 root@YOUR_VPS
```

- Console: `http://127.0.0.1:18081`
- Interactive API docs: `http://127.0.0.1:18081/docs`
- OpenAPI document: `http://127.0.0.1:18081/openapi.json`
- Stable relay: `socks5://127.0.0.1:19080` or `http://127.0.0.1:19080`
- Config: `/etc/default/vespero`
- Service: `vespero.service`

The installer stores the generated control token in the root-only configuration file. Read it when needed with `sudo grep '^VESPERO_TOKEN=' /etc/default/vespero`. Do not expose the control port or an unauthenticated relay directly to the Internet.

### Publish the control plane on an HTTPS port

If Nginx and a Let's Encrypt certificate already exist on the VPS, publish the token-protected web UI/API without exposing the relay:

```bash
sudo VESPERO_PUBLIC_PORT=18443 bash scripts/install-nginx-control.sh control.example.com
```

Open `https://control.example.com:18443`. Véspero remains on `127.0.0.1:18081`; Nginx terminates TLS on the public port. The relay remains private on `127.0.0.1:19080` so the server cannot become an unauthenticated open proxy.

## Put it behind sing-box or Mihomo

sing-box outbound:

```json
{
  "type": "socks",
  "tag": "vespero",
  "server": "127.0.0.1",
  "server_port": 19080
}
```

Mihomo proxy:

```yaml
proxies:
  - name: vespero
    type: socks5
    server: 127.0.0.1
    port: 19080
```

Your downstream client continues connecting to sing-box or Mihomo exactly as before. Only the server-side upstream changes.

## Control it by API

All protected calls accept `Authorization: Bearer <token>`. The built-in Swagger UI at
`/docs` lists every control endpoint and can execute requests directly. Click
**Authorize**, paste the token itself without the `Bearer ` prefix, then use **Try it out**.
The machine-readable OpenAPI 3.1 document is available at `/openapi.json` for agents,
SDK generation, and external automation.

```bash
# Discover providers and whether their local binaries are available
curl -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18081/api/providers

# Direct
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"direct"}' \
  http://127.0.0.1:18081/api/egress/select

# Tor, requesting a German exit
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"tor","country":"DE"}' \
  http://127.0.0.1:18081/api/egress/select

# VPNGate, after choosing an id from /api/nodes
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"provider":"vpngate","node_id":"NODE_ID"}' \
  http://127.0.0.1:18081/api/egress/select
```

The earlier `/api/connect`, `/api/autoconnect`, and `/api/disconnect` endpoints remain compatible. Disconnect now means an explicit fallback to Direct, so the stable relay stays useful. Provider transitions themselves are fail-closed: new connections are rejected rather than leaking through Direct while the chosen route is unavailable.

## Configuration

The important defaults are intentionally local:

| Variable | Default | Purpose |
| --- | --- | --- |
| `VESPERO_CONTROL` | `127.0.0.1:18081` | Web/API listener |
| `VESPERO_RELAY` | `127.0.0.1:19080` | Stable HTTP/SOCKS5 listener |
| `VESPERO_TOKEN` | generated by installer | Control-plane bearer token |
| `VESPERO_TUN` | `vespero0` | VPNGate OpenVPN interface |
| `VESPERO_TOR_CMD` | `tor` | Tor executable |
| `VESPERO_TOR_SOCKS` | `127.0.0.1:19050` | Managed Tor client's local SOCKS port |
| `VESPERO_RELAY_USER` / `VESPERO_RELAY_PASS` | empty | Optional relay authentication |

See [`packaging/default.env`](packaging/default.env) for the complete set. New `VESPERO_*` variables take precedence; existing `VGL_*` deployments continue to work during migration.

## Tor boundaries

Véspero starts a **client-only** Tor process with its own data directory and local SOCKS port. If a country is selected, it writes `ExitNodes {CC}` with `StrictNodes 1` and waits for full bootstrap before activating the route.

That has important consequences:

- Tor support is TCP-only in the current relay.
- A country is a circuit constraint, not a permanent or dedicated IP.
- Some countries may have no usable exits, so selection can fail.
- Tor cannot make unsafe application behavior anonymous. DNS is sent as a SOCKS domain request, but endpoint security still matters.

## Develop and verify

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test

cd web
npm ci
npm run build
```

On Linux, the provider E2E test starts the real service, keeps one relay port,
checks Direct, Tor automatic, Tor country selection, VPNGate, and the return to
Direct against public IP/geo services. It requires `tor`, `openvpn`, `curl`,
`jq`, root access for TUN, and a freshly built binary and web console.

```bash
sudo VESPERO_E2E_FULL=1 ./scripts/e2e-linux.sh
```

Success ends with `E2E_RESULT=PASS`. VPNGate is a live volunteer network, so
the runner tries several current TCP candidates instead of trusting one node.

The architecture and provider extension points are documented in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

---

<div align="center"><em>Véspero does not ask the client to move. It changes the sky beyond it.</em></div>
