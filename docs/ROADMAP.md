# VPNGate Link — Optimization Roadmap

Goal: reach **v0.1.0 — production-grade on Linux / macOS / Windows**, iterated
step by step with each change documented and committed.

## Current baseline

- Backend (Rust): P0–P2 features complete — failover watchdog, concurrent
  probing, relay auth, upstream proxy, DNS-over-tun, geo/ASN enrichment,
  structured diagnostics, relay concurrency cap. 13 unit tests, clippy clean.
- Frontend (React 19 + Vite 8): clean, 0 npm vulnerabilities.
- Platforms:
  - **Linux** — production (SO_BINDTODEVICE + policy routing).
  - **macOS** — dev only today; **feasible** via `IP_BOUNDIF`.
  - **Windows** — experimental today; **feasible** via `IP_UNICAST_IF` + TAP.

The cross-platform core insight: all three OSes expose a "bind this socket's
outbound traffic to a specific interface" knob — Linux `SO_BINDTODEVICE`,
macOS `IP_BOUNDIF`, Windows `IP_UNICAST_IF`. Generalizing `bind_to_device` is
what unlocks multi-platform.

---

## Phase 1 — Production robustness (Linux, current target)

Highest value, lowest risk. Closes the gaps that bite in real deployments.

- [ ] 1.1 Graceful shutdown — SIGTERM/SIGINT handler stops OpenVPN, flushes
      policy routing (`ip rule/route del table 100`), removes the tun device,
      persists runtime state.
- [ ] 1.2 Single-flight enrichment — serialize `enrich_nodes` so concurrent
      refresh cycles don't exceed ip-api's 45 req/min and don't double-query.
- [ ] 1.3 Watchdog log throttle — don't log a line every 30 s exit-IP probe;
      only log on state change. Add a lighter liveness path (ping the tun
      gateway) between full exit-IP probes.
- [ ] 1.4 Probe config sanitization — strip/override `dev`, `route`,
      `redirect-gateway` directives in the throwaway UDP-probe config so they
      cannot collide with `--dev vglpN`.
- [ ] 1.5 Error propagation — replace critical `.ok()` swallows (policy
      routing, `save_runtime`) with logged, structured errors.
- [ ] 1.6 Persistent logs — ring buffer to `data_dir/vpngate-link.log` with
      size-based rotation; keep the in-memory buffer for the UI.

## Phase 2 — Cross-platform tunnel binding (the all-platform core)

- [ ] 2.1 Abstract an `OutboundBinder` trait in `proxy.rs` with a
      `bind_to_interface(socket, iface)` method.
- [ ] 2.2 Linux impl via `SO_BINDTODEVICE` (existing, becomes one branch).
- [ ] 2.3 macOS impl via `IP_BOUNDIF` (interface index); CI build on macOS.
- [ ] 2.4 Windows impl via `IP_UNICAST_IF`; handle OpenVPN TAP adapter naming.
- [ ] 2.5 Per-platform setup docs (macOS utun, Windows TAP) under
      `docs/platforms/`.

## Phase 3 — Feature parity (the deferred P3 set)

- [ ] 3.1 i18n — Chinese console UI + country-name translation table.
- [ ] 3.2 `GET /api/config/<id>` — download the OpenVPN profile for a node.
- [ ] 3.3 OpenVPN version-adaptive ciphers — detect `openvpn --version`,
      branch `--data-ciphers` (2.4 vs 2.5).
- [ ] 3.4 CLI menu — `vpngate-link status|connect|disconnect|list` subcommand.
- [ ] 3.5 Full `last_diagnosis` surfacing in the UI + `.log` export button.

## Phase 4 — Quality & security hardening

- [ ] 4.1 Integration tests — Docker image with `/dev/net/tun`; CI matrix
      across ubuntu-22.04/24.04, macos-latest, windows-latest.
- [ ] 4.2 Control API rate limiting; optional TLS / mTLS for the control port.
- [ ] 4.3 Frontend — websocket/SSE live logs; granular refresh instead of
      full `loadAll`.
- [ ] 4.4 LXC/OpenVZ detection — clear `ERR_TUN_NOT_AVAILABLE` before connect
      attempt.
- [ ] 4.5 Coverage + fuzz the parsers (`dns`, `catalog` CSV, HTTP/SOCKS5).

## Phase 5 — Distribution & release

- [ ] 5.1 macOS release artifact (`.tar.gz`).
- [ ] 5.2 Windows MSI/zip improvements, arm64 Windows.
- [ ] 5.3 `v0.1.0` tag + release notes; refresh README badges.

---

## How we work this list

- One checklist item per commit, in dependency order within a phase.
- Each item: implement → `cargo fmt && cargo clippy -D warnings && cargo test`
  → `npm run build` if frontend → commit with a clear message.
- Update this file (tick the box) in the same commit.
- Push batches of commits to `main` when a sub-phase is green.
