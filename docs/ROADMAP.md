# Véspero roadmap

Véspero 0.1 establishes the product boundary: one stable local relay, a provider-aware control plane, and Direct / VPNGate / Tor adapters.

## Next horizons

- [ ] Provider health contract and provider-specific readiness details in `/api/providers`.
- [ ] Persist the selected provider intent and optionally restore it after restart.
- [ ] Tor circuit renewal without restarting the whole client process.
- [ ] Custom SOCKS5 and HTTP upstream provider with optional credentials.
- [ ] WireGuard provider with interface lifecycle management.
- [ ] Policy rules that choose providers per domain, destination CIDR, or caller token.
- [ ] WebSocket/SSE status stream instead of polling.
- [ ] Auditable API keys with read/select/admin scopes.
- [ ] Signed release packages, container image, and migration tooling from pre-0.1 installs.

## Deliberate non-goals

- Running a Tor relay or reimplementing the Tor protocol.
- Claiming that every provider is anonymous, residential, or trustworthy.
- Replacing sing-box, Mihomo, Hysteria2, or other client-facing proxy protocols.
- Breaking the stable relay address whenever an egress changes.
