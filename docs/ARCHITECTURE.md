# Véspero architecture

Véspero separates the stable proxy surface from the changing egress. The control plane never asks downstream clients to learn provider-specific configuration.

## Runtime path

```text
HTTP/SOCKS5 listener
        │
        │ snapshots the route once per accepted request
        ▼
EgressRoute
  ├─ Direct
  ├─ Interface { device, DNS policy }
  ├─ Socks5 { server }
  └─ Blocked { reason }
        │
        ▼
target TCP connection
```

`AppState.egress_route` is an `Arc<RwLock<EgressRoute>>`. Every new target connection clones the current value. A control-plane switch therefore has deterministic semantics:

- existing connections retain their original socket and finish normally;
- new connections use the newly active route;
- the public relay address remains unchanged.

## Control path

`POST /api/egress/select` accepts a `SelectEgressRequest`. `egress::select` serializes all provider transitions with `connect_lock`, stops conflicting managed processes, activates the provider, and updates both the route and the public `RuntimeStatus`.

The compatibility endpoints are adapters:

- `/api/connect` selects `vpngate` with a node id;
- `/api/autoconnect` runs the VPNGate policy selector, then selects that node;
- `/api/disconnect` selects `direct`.

## Provider adapters

### Direct

No managed process. Tokio connects to the requested host using the host network.

### VPNGate

The catalog, enrichment, selection, probe, and watchdog modules remain VPNGate-specific. After OpenVPN reaches `Initialization Sequence Completed`, Véspero activates an `Interface` route. On Linux, every relay socket uses `SO_BINDTODEVICE`; optional DNS resolution is also bound to that interface.

### Tor

Véspero writes a small client-only `torrc`, starts the configured Tor binary, waits for `Bootstrapped 100%`, then activates a `Socks5` route. Target hostnames are passed to the upstream SOCKS server as domain names, so Véspero does not resolve them before Tor.

Véspero is not a Tor relay and does not implement the Tor protocol.

## Adding another provider

An adapter needs four pieces:

1. Add its stable id to `ProviderId` and expose a truthful `ProviderDescriptor`.
2. Validate its selection fields in `egress::select`.
3. Own its process/config lifecycle in a focused module; process transitions must run while `connect_lock` is held.
4. Activate one of the existing `EgressRoute` variants—or add a small new transport route if the provider cannot be represented by Direct, Interface, or SOCKS5.

Provider-specific data must not leak into the relay protocol. The web console may offer richer controls, but API callers and downstream proxies should keep using the same relay address.

## Safety invariants

- Control and relay listeners default to loopback.
- Provider transitions and failed activations are fail-closed: new connections are blocked until a route is ready or the user explicitly selects Direct.
- Only one managed egress transition can run at a time.
- Provider type remains explicit in status and UI.
- Tor country selection is validated as a two-letter ISO code.
- VPNGate and Tor are third-party networks. Véspero makes no anonymity, availability, or trust claim for their exits.
