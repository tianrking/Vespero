import React from "react";
import { createRoot } from "react-dom/client";
import {
  Activity,
  Ban,
  Cable,
  CheckCircle2,
  CircleStop,
  Compass,
  Gauge,
  Globe2,
  Loader2,
  MoonStar,
  Navigation,
  Play,
  RefreshCw,
  Save,
  Search,
  Server,
  SlidersHorizontal,
  Sparkles,
  Star,
  Terminal,
  Wifi
} from "lucide-react";
import "../../localproxy/flags.css";
import "./styles.css";

type NodeStatus = "new" | "available" | "failed" | "active";
type RouteMode = "auto" | "fixed_country" | "fixed_node" | "favorites";
type RouteIpType = "all" | "residential" | "hosting";
type ProviderId = "direct" | "vpngate" | "tor";
type ConnectionPhase =
  | "ready"
  | "queued"
  | "stopping_previous"
  | "preparing"
  | "starting"
  | "connecting"
  | "authenticating"
  | "configuring_tunnel"
  | "verifying"
  | "connected"
  | "cancelled"
  | "failed";

type ActiveEgress = {
  provider: ProviderId;
  label: string;
  country?: string;
  node_id?: string;
  since: number;
};

type ProviderDescriptor = {
  id: ProviderId;
  name: string;
  kind: string;
  description: string;
  available: boolean;
  unavailable_reason?: string;
  supports_countries: boolean;
  supports_nodes: boolean;
  tcp_only: boolean;
};

type Diagnosis = {
  code: number;
  tag: string;
  message: string;
  hint?: string;
};

type ConnectionProgress = {
  operation_id: number;
  phase: ConnectionPhase;
  percent: number;
  provider: ProviderId;
  label: string;
  country?: string;
  node_id?: string;
  message: string;
  cancellable: boolean;
  started_at: number;
  updated_at: number;
};

type Node = {
  id: string;
  country: string;
  country_short: string;
  host_name: string;
  ip: string;
  remote_host: string;
  remote_port: number;
  proto: string;
  score: number;
  ping: number;
  speed: number;
  sessions: number;
  latency_ms: number | null;
  status: NodeStatus;
  last_error: string | null;
  ip_type?: string;
  owner?: string;
};

type RuntimeStatus = {
  active_node_id: string | null;
  connecting: boolean;
  relay_addr: string;
  control_addr: string;
  last_message: string;
  last_refresh_at: number | null;
  node_count: number;
  auth_enabled: boolean;
  last_diagnosis?: Diagnosis | null;
  relay_auth_enabled?: boolean;
  active_egress: ActiveEgress;
  egress_ready: boolean;
  connection: ConnectionProgress;
};

type Settings = {
  connection_enabled: boolean;
  route_mode: RouteMode;
  country: string;
  fixed_node_id: string;
  favorite_node_ids: string[];
  fallback_to_any: boolean;
  routing_ip_type: RouteIpType;
};

type LogEntry = {
  ts: number;
  level: string;
  module: string;
  message: string;
};

type NodeTestResult = {
  id: string;
  ok: boolean;
  latency_ms: number | null;
  message: string;
};

type SortMode = "recommended" | "latency" | "score" | "speed" | "sessions" | "country";
type FavoriteFilter = "all" | "favorites" | "plain";
type ReachabilityFilter = "all" | "reachable" | "untested" | "failed" | "fast";

const emptySettings: Settings = {
  connection_enabled: true,
  route_mode: "auto",
  country: "",
  fixed_node_id: "",
  favorite_node_ids: [],
  fallback_to_any: true,
  routing_ip_type: "all"
};

const zhRegion = new Intl.DisplayNames(["zh-CN"], { type: "region" });
const enRegion = new Intl.DisplayNames(["en"], { type: "region" });
function RegionFlag({ code }: { code: string }) {
  return code ? <i className={"vpFlag f" + code} aria-hidden="true" /> : null;
}
type LocalStatus = {
  PingMS?: Record<string, number>; CatalogAt: number; HTTPSMS: number; CheckedAt: number;
  Regions?: Record<string, string>; AutoCountry: string;
  Selected: string; Entry: string; Exit: string; Country: string;
  Nodes: string[] | null; Message: string;
};

function LocalProxy({ request }: { request: <T>(path: string, init?: RequestInit) => Promise<T> }) {
  const [data, setData] = React.useState<LocalStatus>();
  const [error, setError] = React.useState("");
  const [fastest, setFastest] = React.useState(false);
  const [region, setRegion] = React.useState("");
  const [query, setQuery] = React.useState("");
  const [expanded, setExpanded] = React.useState(false);
  const [pending, setPending] = React.useState(false);
  const path = "/api/local-proxy";
  React.useEffect(() => {
    let stopped = false;
    let timer: number;
    async function refresh() {
      try {
        const result = await request<LocalStatus>(path);
        if (!stopped) setData(result);
      } catch {
        if (!stopped) setData(undefined);
      } finally {
        if (!stopped) timer = window.setTimeout(refresh, 3000);
      }
    }
    refresh();
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [request, pending]);

  async function connect(ip: string) {
    setPending(true);
    setError("");
    try {
      await request(path, {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ip }),
      });

    } catch (err) {
      setError(err instanceof Error ? err.message : "切换失败");
    } finally { setPending(false); }
  }

  const nodes = data?.Nodes || [];
  const ping = data?.PingMS || {};
  const countryOf = (ip: string) => data?.Regions?.[ip] || data?.Country || "";
  const counts = new Map<string, number>();
  for (const ip of nodes) {
    const cc = countryOf(ip);
    if (cc) counts.set(cc, (counts.get(cc) || 0) + 1);
  }
  const results = nodes.filter(ip => {
    const cc = countryOf(ip);
    return (!region || region === cc) && [ip, cc, cc && zhRegion.of(cc), cc && enRegion.of(cc)]
      .join(" ").toLowerCase().includes(query.trim().toLowerCase());
  });

  if (fastest) results.sort((a,b) => (ping[a] || Infinity) - (ping[b] || Infinity));

  return (
    <section className="localProxy" aria-label="独立 HTTP 代理">
      <div><strong><Cable size={16} /> 独立 HTTP 代理</strong><code>127.0.0.1:8888</code></div>
      {data ? <>
        <div><small><RegionFlag code={countryOf(data.Entry || data.Selected)} />
          {countryOf(data.Entry || data.Selected)} · {data.Message}</small>
          <span>入口 {data.Entry || data.Selected || "—"}　出口 {data.Exit || "—"}</span>
          <small title="经隧道请求 api.ipify.org 的完整耗时">隧道 HTTPS 耗时 {data.HTTPSMS ? data.HTTPSMS + " ms · " + new Date(data.CheckedAt).toLocaleTimeString() + " 实测" : "—"}</small></div>
        <button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
          {expanded ? "收起节点" : "选择节点"} · {counts.size} 个国家和地区
        </button>
        {expanded && <div className="localDirectory">
          <div className="localSearch">
            <input type="search" aria-label="搜索国家、代码或 IP" placeholder="搜索国家、代码或 IP"
              value={query} onChange={e => setQuery(e.target.value)} />
            <span>{results.length} 个节点</span>
            <button aria-pressed={fastest} onClick={() => setFastest(!fastest)}>{fastest ? "延迟优先 ↑" : "按延迟排序"}</button>
            <button disabled={pending} onClick={() => connect("auto")}>自动选择 · {data.AutoCountry || "JP"}</button>
          </div>
          <nav aria-label="国家索引">
            {["", ...Array.from(counts.keys()).sort()].map(cc => (
              <button key={cc} aria-pressed={region === cc} onClick={() => { setRegion(cc); setQuery(""); }}>
                <RegionFlag code={cc} />{cc ? zhRegion.of(cc) + " " + cc : "全部"} · {cc ? counts.get(cc) : nodes.length}
              </button>
            ))}
          </nav>
          <small>VPN Gate 公布的 Ping · {data.CatalogAt ? new Date(data.CatalogAt).toLocaleTimeString() + " 更新目录" : "等待更新"}</small>
          <div className="localRows">
            {results.map(ip => {
              const cc = countryOf(ip);
              return <div key={ip}>
                <span><RegionFlag code={cc} />{cc && zhRegion.of(cc)} {cc}</span>
                <code>{ip}</code>
                <small>{ping[ip] ? ping[ip] + " ms" : "暂无数据"}</small>
                <button disabled={pending} onClick={() => connect(ip)}>
                  {ip === data.Selected ? "重新连接" : ip === data.Entry ? "固定此节点" : "连接"}
                </button>
              </div>;
            })}
            {!results.length && <p>没有匹配的节点，请切换国家或清空搜索。</p>}
          </div>
          <small>国旗表示 VPN Gate 入口所在地。筛选不切换连接。</small>
        </div>}
      </> : <span>独立代理未连接 · 可单独启动 vespero-local</span>}
      {error && <small role="alert">{error}</small>}
    </section>
  );
}

function App() {
  const torCountryId = React.useId();
  const [token, setToken] = React.useState(localStorage.getItem("vespero_token") || localStorage.getItem("vgl_token") || "");
  const [tokenInput, setTokenInput] = React.useState("");
  const [status, setStatus] = React.useState<RuntimeStatus | null>(null);
  const [providers, setProviders] = React.useState<ProviderDescriptor[]>([]);
  const [torCountry, setTorCountry] = React.useState("US");
  const [settings, setSettings] = React.useState<Settings>(emptySettings);
  const [nodes, setNodes] = React.useState<Node[]>([]);
  const [logs, setLogs] = React.useState<LogEntry[]>([]);
  const [filter, setFilter] = React.useState("");
  const [countryFilter, setCountryFilter] = React.useState("all");
  const [protoFilter, setProtoFilter] = React.useState("all");
  const [statusFilter, setStatusFilter] = React.useState<NodeStatus | "all">("all");
  const [favoriteFilter, setFavoriteFilter] = React.useState<FavoriteFilter>("all");
  const [reachabilityFilter, setReachabilityFilter] = React.useState<ReachabilityFilter>("all");
  const [sortMode, setSortMode] = React.useState<SortMode>("recommended");
  const [scanLimit, setScanLimit] = React.useState(40);
  const [busy, setBusy] = React.useState("");
  const [notice, setNotice] = React.useState("Ready");
  const [exitIp, setExitIp] = React.useState("-");
  const [relayOk, setRelayOk] = React.useState<boolean | null>(null);
  const [authState, setAuthState] = React.useState<"unknown" | "ok" | "error">("unknown");
  const routeRequestId = React.useRef(0);

  const resetControlData = React.useCallback(() => {
    setStatus(null);
    setProviders([]);
    setSettings(emptySettings);
    setNodes([]);
    setLogs([]);
    setExitIp("-");
    setRelayOk(null);
  }, []);

  const request = React.useCallback(
    async <T,>(path: string, init: RequestInit = {}): Promise<T> => {
      const headers = new Headers(init.headers || {});
      if (token) headers.set("authorization", `Bearer ${token}`);
      const res = await fetch(path, { ...init, headers });
      const data = await res.json();
      if (!res.ok || data.ok === false) {
        throw new Error(data.error || res.statusText);
      }
      return data;
    },
    [token]
  );

  const loadAll = React.useCallback(async () => {
    const statusData = await request<RuntimeStatus>("/api/status");
    const [providerData, nodesData, settingsData, logsData] = await Promise.all([
      request<{ providers: ProviderDescriptor[] }>("/api/providers"),
      request<{ nodes: Node[] }>("/api/nodes"),
      request<Settings>("/api/settings"),
      request<{ logs: LogEntry[] }>("/api/logs")
    ]);
    setStatus(statusData);
    setProviders(providerData.providers);
    setNodes(nodesData.nodes);
    setSettings(settingsData);
    setLogs(logsData.logs.slice(-200).reverse());
    setAuthState("ok");
    return statusData;
  }, [request]);

  React.useEffect(() => {
    setAuthState("unknown");
    loadAll()
      .then((statusData) => setNotice(statusData.last_message || "Ready"))
      .catch((err) => {
        const message = err instanceof Error ? err.message : String(err);
        setNotice(message);
        if (message.toLowerCase().includes("unauthorized")) {
          resetControlData();
          setAuthState("error");
        }
      });
  }, [loadAll, resetControlData, token]);

  const routeBusy =
    busy.startsWith("connect:") ||
    busy.startsWith("egress:") ||
    busy === "auto" ||
    busy === "disconnect";

  React.useEffect(() => {
    if (authState !== "ok") return;
    let disposed = false;
    let polling = false;
    const poll = async () => {
      if (polling) return;
      polling = true;
      try {
        const next = await request<RuntimeStatus>("/api/status");
        if (!disposed) setStatus(next);
      } catch {
        // The full action request owns authentication errors. Progress polling
        // stays quiet so it cannot replace a more useful action error.
      } finally {
        polling = false;
      }
    };
    void poll();
    const timer = window.setInterval(poll, status?.connecting || routeBusy ? 500 : 2500);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [authState, request, routeBusy, status?.connecting, token]);

  async function run(label: string, fn: () => Promise<void>) {
    setBusy(label);
    try {
      await fn();
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setNotice(message);
      if (message.toLowerCase().includes("unauthorized")) {
        resetControlData();
        setAuthState("error");
      }
    } finally {
      setBusy("");
    }
  }

  async function runRoute(label: string, success: string, fn: () => Promise<void>) {
    const requestId = ++routeRequestId.current;
    setBusy(label);
    setExitIp("-");
    try {
      await fn();
      if (requestId !== routeRequestId.current) return;
      await loadAll();
      if (requestId === routeRequestId.current) setNotice(success);
    } catch (err) {
      if (requestId !== routeRequestId.current) return;
      const message = err instanceof Error ? err.message : String(err);
      if (!message.toLowerCase().includes("superseded")) setNotice(message);
      if (message.toLowerCase().includes("unauthorized")) {
        resetControlData();
        setAuthState("error");
      }
    } finally {
      if (requestId === routeRequestId.current) setBusy("");
    }
  }

  const favorites = React.useMemo(
    () => new Set(settings.favorite_node_ids),
    [settings.favorite_node_ids]
  );
  const activeNode = nodes.find((node) => node.id === status?.active_node_id);
  const activeEgress = status?.active_egress;
  const providerById = React.useMemo(
    () => new Map(providers.map((provider) => [provider.id, provider])),
    [providers]
  );
  const countryOptions = React.useMemo(
    () =>
      Array.from(
        new Map(
          nodes
            .filter((node) => node.country || node.country_short)
            .map((node) => [node.country_short || node.country, `${node.country_short || "XX"} ${node.country}`.trim()])
        ).entries()
      ).sort((a, b) => a[1].localeCompare(b[1])),
    [nodes]
  );
  const protoOptions = React.useMemo(
    () => Array.from(new Set(nodes.map((node) => node.proto).filter(Boolean))).sort(),
    [nodes]
  );
  const summary = React.useMemo(() => {
    const reachable = nodes.filter((node) => node.status === "available" || node.status === "active").length;
    const failed = nodes.filter((node) => node.status === "failed").length;
    const tested = nodes.filter((node) => node.latency_ms !== null || node.status === "failed").length;
    return { reachable, failed, tested };
  }, [nodes]);
  const filteredNodes = React.useMemo(() => {
    const q = filter.trim().toLowerCase();
    const matchesText = (node: Node) => {
      if (!q) return true;
      return `${node.id} ${node.country} ${node.country_short} ${node.host_name} ${node.ip} ${node.remote_host} ${node.remote_port} ${node.proto}`
        .toLowerCase()
        .includes(q);
    };
    const effectiveLatency = (node: Node) => node.latency_ms ?? (node.ping > 0 ? node.ping : null);
    const list = nodes.filter((node) => {
      if (!matchesText(node)) return false;
      if (countryFilter !== "all" && node.country_short !== countryFilter && node.country !== countryFilter) return false;
      if (protoFilter !== "all" && node.proto !== protoFilter) return false;
      if (statusFilter !== "all" && node.status !== statusFilter) return false;
      if (favoriteFilter === "favorites" && !favorites.has(node.id)) return false;
      if (favoriteFilter === "plain" && favorites.has(node.id)) return false;
      if (reachabilityFilter === "reachable" && node.status !== "available" && node.status !== "active") return false;
      if (reachabilityFilter === "untested" && (node.latency_ms !== null || node.status === "failed" || node.status === "available" || node.status === "active")) return false;
      if (reachabilityFilter === "failed" && node.status !== "failed") return false;
      if (reachabilityFilter === "fast") {
        const latency = effectiveLatency(node);
        if (latency === null || latency > 120) return false;
      }
      return true;
    });

    return [...list].sort((a, b) => {
      const latencyA = a.latency_ms ?? (a.ping > 0 ? a.ping : Number.MAX_SAFE_INTEGER);
      const latencyB = b.latency_ms ?? (b.ping > 0 ? b.ping : Number.MAX_SAFE_INTEGER);
      if (sortMode === "latency") return latencyA - latencyB;
      if (sortMode === "score") return b.score - a.score;
      if (sortMode === "speed") return b.speed - a.speed;
      if (sortMode === "sessions") return a.sessions - b.sessions;
      if (sortMode === "country") return `${a.country_short}${a.country}`.localeCompare(`${b.country_short}${b.country}`);
      const statusRank = (node: Node) => (node.status === "active" ? 0 : node.status === "available" ? 1 : node.status === "new" ? 2 : 3);
      return statusRank(a) - statusRank(b) || latencyA - latencyB || b.score - a.score || a.sessions - b.sessions;
    });
  }, [countryFilter, favoriteFilter, favorites, filter, nodes, protoFilter, reachabilityFilter, sortMode, statusFilter]);
  const controlsDisabled = Boolean(busy) || authState !== "ok";
  const routeControlsDisabled = authState !== "ok";

  function saveToken() {
    const nextToken = tokenInput.trim();
    if (!nextToken) {
      setNotice(token ? "Enter a new password to replace the stored password" : "Control password is required");
      return;
    }
    localStorage.setItem("vespero_token", nextToken);
    localStorage.removeItem("vgl_token");
    setToken(nextToken);
    setTokenInput("");
    setNotice("Checking password");
    setAuthState("unknown");
  }

  function clearToken() {
    localStorage.removeItem("vespero_token");
    localStorage.removeItem("vgl_token");
    setToken("");
    setTokenInput("");
    resetControlData();
    setNotice("Control password removed");
    setAuthState("error");
  }

  function resetFilters() {
    setFilter("");
    setCountryFilter("all");
    setProtoFilter("all");
    setStatusFilter("all");
    setFavoriteFilter("all");
    setReachabilityFilter("all");
    setSortMode("recommended");
    setNotice("Filters reset");
  }

  async function refreshRoutes() {
    await run("refresh", async () => {
      const res = await request<{ count: number }>("/api/refresh", { method: "POST" });
      await loadAll();
      setNotice(`Loaded ${res.count} routes`);
    });
  }

  async function connectNode(id: string) {
    await runRoute(`connect:${id}`, `Connected to ${id}`, async () => {
      await request("/api/connect", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id })
      });
    });
  }

  async function selectEgress(provider: ProviderId, options: { node_id?: string; country?: string } = {}) {
    await runRoute(
      `egress:${provider}`,
      `${provider === "direct" ? "Direct" : provider === "tor" ? "Tor" : "VPNGate"} egress selected`,
      async () => {
        await request("/api/egress/select", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ provider, ...options })
        });
      }
    );
  }

  async function testNode(id: string) {
    await run(`test:${id}`, async () => {
      const res = await request<{ result: NodeTestResult }>("/api/test_node", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id })
      });
      await loadAll();
      setNotice(`${res.result.ok ? "Reachable" : "Failed"}: ${res.result.message}`);
    });
  }

  async function scanFilteredNodes() {
    await run("scan", async () => {
      const ids = filteredNodes.slice(0, scanLimit).map((node) => node.id);
      if (ids.length === 0) {
        setNotice("No routes match current filters");
        return;
      }
      const res = await request<{ tested: number; available: number; results: NodeTestResult[] }>("/api/test_nodes", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ids })
      });
      await loadAll();
      setNotice(`Scanned ${res.tested} routes, ${res.available} reachable`);
    });
  }

  async function toggleFavorite(id: string) {
    await run(`favorite:${id}`, async () => {
      const res = await request<{ settings: Settings }>("/api/favorite", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ id })
      });
      setSettings(res.settings);
      setNotice(res.settings.favorite_node_ids.includes(id) ? "Route added to favorites" : "Route removed from favorites");
    });
  }

  async function saveSettings() {
    await run("settings", async () => {
      const res = await request<{ settings: Settings }>("/api/settings", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(settings)
      });
      setSettings(res.settings);
      setNotice("Settings saved");
    });
  }

  async function autoConnect() {
    await runRoute("auto", "VPNGate auto selection complete", async () => {
      await request("/api/autoconnect", { method: "POST" });
    });
  }

  async function disconnect() {
    await runRoute("disconnect", "Direct egress selected", async () => {
      await request("/api/disconnect", { method: "POST" });
    });
  }

  async function checkHealth() {
    await run("health", async () => {
      const health = await request<{ relay: { ok: boolean } }>("/api/health");
      setRelayOk(health.relay.ok);
      setNotice(health.relay.ok ? "Relay is listening" : "Relay is unavailable");
    });
  }

  async function checkExitIp() {
    await run("exit", async () => {
      setExitIp("Checking…");
      try {
        const res = await request<{ ip: string; latency_ms: number }>("/api/exit_ip");
        setExitIp(`${res.ip} (${res.latency_ms} ms)`);
        await loadAll();
        setNotice("Exit IP checked");
      } catch (err) {
        setExitIp("-");
        throw err;
      }
    });
  }

  return (
    <div className="shell">
      <header className="topbar">
        <div className="brand">
          <img src="/vespero-mark.svg" alt="" />
          <div>
            <h1>Véspero</h1>
            <p>Una luz. Todos los rumbos.</p>
          </div>
        </div>
        <div className="tokenBox">
          <span className={`authBadge ${authState}`}>
            {authState === "ok" ? "Authorized" : authState === "error" ? token ? "Invalid password" : "Password needed" : "Checking"}
          </span>
          <input
            value={tokenInput}
            onChange={(event) => setTokenInput(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Enter") saveToken(); }}
            type="password"
            autoComplete="off"
            spellCheck={false}
            placeholder={token ? "Password stored · enter to replace" : "Control password"}
          />
          <button disabled={!tokenInput.trim()} onClick={saveToken}><Save size={16} /> Save</button>
          <button className="danger" disabled={!token} onClick={clearToken}><Ban size={16} /> Clear</button>
        </div>
      </header>

      <main className="main">
        <section className="hero">
          <div className="heroCopy">
            <span className="eyebrow"><Sparkles size={14} /> Egress control plane</span>
            <h2>Keep the connection.<br /><em>Choose what lies beyond it.</em></h2>
            <p>One stable HTTP/SOCKS5 endpoint. Every new connection follows the route you choose here.</p>
          </div>
          <div className="activeBeacon">
            <div className="beacon"><Navigation size={28} /></div>
            <span>Active egress</span>
            <strong>{authState !== "ok" ? "Authorization required" : status?.connecting ? status.connection.label : status?.egress_ready === false ? "Route unavailable" : activeEgress?.label || "Unknown"}</strong>
            <small>{authState !== "ok" ? "Enter the control password above" : status?.connecting ? status.connection.message : status?.egress_ready === false ? status.last_message : activeEgress?.provider === "vpngate" ? activeNode?.remote_host : activeEgress?.provider === "tor" ? "Tor SOCKS upstream · TCP" : "Host network"}</small>
          </div>
        </section>

        {authState === "ok" && <LocalProxy request={request} />}

        {authState === "ok" && status?.connection ? (
          <ConnectionJourney
            progress={status.connection}
            connecting={status.connecting}
            onCancel={disconnect}
            disabled={routeControlsDisabled}
          />
        ) : null}

        <section className="providerSection">
          <div className="sectionTitle">
            <div>
              <span>01 / Choose a horizon</span>
              <h2>Exit providers</h2>
            </div>
            <p>Provider type is always visible—an exit is a route, not a promise of anonymity.</p>
          </div>
          <div className="providerGrid">
            <ProviderCard
              icon={<Cable />}
              name="Direct"
              kind="LOCAL"
              description="Leave through this machine's own network. Fast, predictable, and always available."
              active={activeEgress?.provider === "direct" && status?.egress_ready !== false}
              available={authState === "ok"}
              unavailableReason={authState === "ok" ? undefined : "Authorize the control plane first"}
              action="Use direct"
              busy={routeControlsDisabled}
              onSelect={() => selectEgress("direct")}
            />
            <ProviderCard
              icon={<Globe2 />}
              name="VPNGate"
              kind="COMMUNITY"
              description="A public OpenVPN catalog with node testing, country filters, favorites, and failover."
              active={activeEgress?.provider === "vpngate" && status?.egress_ready !== false}
              available={authState === "ok" && (providerById.get("vpngate")?.available ?? false)}
              unavailableReason={authState === "ok" ? providerById.get("vpngate")?.unavailable_reason : "Authorize the control plane first"}
              action="Choose best node"
              busy={routeControlsDisabled}
              onSelect={autoConnect}
            />
            <ProviderCard
              icon={<MoonStar />}
              name="Tor"
              kind="NETWORK · TCP"
              description="One managed Tor client, exposed as a local SOCKS upstream with an optional exit country."
              active={activeEgress?.provider === "tor" && status?.egress_ready !== false}
              available={authState === "ok" && (providerById.get("tor")?.available ?? false)}
              unavailableReason={authState === "ok" ? providerById.get("tor")?.unavailable_reason : "Authorize the control plane first"}
              action="Route through Tor"
              busy={routeControlsDisabled}
              onSelect={() => selectEgress("tor", { country: torCountry || undefined })}
            >
              <div className="countryPicker">
                <label htmlFor={torCountryId}>Exit country</label>
                <select id={torCountryId} value={torCountry} onChange={(event) => setTorCountry(event.target.value)}>
                  <option value="">Automatic</option>
                  {TOR_COUNTRIES.map(([code, name]) => <option key={code} value={code}>{code} · {name}</option>)}
                </select>
              </div>
            </ProviderCard>
          </div>
        </section>

        <section className="metrics">
          <Metric icon={<Compass />} label="Provider" value={authState === "ok" ? activeEgress?.provider?.toUpperCase() || "-" : "-"} hint={authState === "ok" ? activeEgress?.label || "Unknown" : "Authorization required"} />
          <Metric icon={<Wifi />} label="Relay" value={status?.relay_addr || "-"} hint={`${relayOk === null ? "Not checked" : relayOk ? "Listening" : "Down"}${status?.relay_auth_enabled ? " · auth on" : ""}`} />
          <Metric icon={<Server />} label="Routes" value={String(status?.node_count || nodes.length)} hint={`${summary.reachable} reachable, ${favorites.size} favorites`} />
          <Metric icon={<Gauge />} label="Exit IP" value={exitIp} hint={notice} />
        </section>

        {status?.last_diagnosis && (
          <section className="diagnosis">
            <Ban size={18} />
            <div>
              <strong>[{status.last_diagnosis.code} {status.last_diagnosis.tag}] {status.last_diagnosis.message}</strong>
              {status.last_diagnosis.hint ? <p>{status.last_diagnosis.hint}</p> : null}
            </div>
          </section>
        )}

        <section className="actions">
          <button className="primary" disabled={controlsDisabled} onClick={refreshRoutes}><RefreshCw size={16} /> Refresh</button>
          <button disabled={controlsDisabled} onClick={scanFilteredNodes}><CheckCircle2 size={16} /> Scan Visible</button>
          <button disabled={controlsDisabled} onClick={autoConnect}><Play size={16} /> Auto</button>
          <button disabled={controlsDisabled} onClick={checkHealth}><Activity size={16} /> Health</button>
          <button disabled={controlsDisabled} onClick={checkExitIp}><Wifi size={16} /> Exit IP</button>
          <button disabled={Boolean(busy)} onClick={resetFilters}><SlidersHorizontal size={16} /> Reset Filters</button>
          <button className="danger" disabled={routeControlsDisabled} onClick={disconnect}>
            {status?.connecting ? <CircleStop size={16} /> : <Ban size={16} />}
            {status?.connecting ? "Cancel & use direct" : "Fall back to direct"}
          </button>
          <div className="search">
            <Search size={16} />
            <input value={filter} onChange={(event) => setFilter(event.target.value)} placeholder="Filter country, endpoint, protocol" />
          </div>
        </section>

        <section className="filters">
          <Field label="Country">
            <select value={countryFilter} onChange={(event) => setCountryFilter(event.target.value)}>
              <option value="all">All countries</option>
              {countryOptions.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </select>
          </Field>
          <Field label="Protocol">
            <select value={protoFilter} onChange={(event) => setProtoFilter(event.target.value)}>
              <option value="all">All protocols</option>
              {protoOptions.map((proto) => <option key={proto} value={proto}>{proto.toUpperCase()}</option>)}
            </select>
          </Field>
          <Field label="Status">
            <select value={statusFilter} onChange={(event) => setStatusFilter(event.target.value as NodeStatus | "all")}>
              <option value="all">All statuses</option>
              <option value="new">New</option>
              <option value="available">Available</option>
              <option value="failed">Failed</option>
              <option value="active">Active</option>
            </select>
          </Field>
          <Field label="Favorites">
            <select value={favoriteFilter} onChange={(event) => setFavoriteFilter(event.target.value as FavoriteFilter)}>
              <option value="all">All routes</option>
              <option value="favorites">Favorites only</option>
              <option value="plain">Not favorites</option>
            </select>
          </Field>
          <Field label="Reachability">
            <select value={reachabilityFilter} onChange={(event) => setReachabilityFilter(event.target.value as ReachabilityFilter)}>
              <option value="all">Any reachability</option>
              <option value="reachable">Reachable</option>
              <option value="untested">Untested</option>
              <option value="failed">Failed</option>
              <option value="fast">Fast under 120 ms</option>
            </select>
          </Field>
          <Field label="Sort">
            <select value={sortMode} onChange={(event) => setSortMode(event.target.value as SortMode)}>
              <option value="recommended">Recommended</option>
              <option value="latency">Latency</option>
              <option value="score">Score</option>
              <option value="speed">Speed</option>
              <option value="sessions">Low load</option>
              <option value="country">Country</option>
            </select>
          </Field>
          <Field label="Scan limit">
            <input type="number" min="1" max="200" value={scanLimit} onChange={(event) => setScanLimit(Math.max(1, Math.min(200, Number(event.target.value) || 1)))} />
          </Field>
        </section>

        <section className="workspace">
          <div className="panel routes">
            <div className="panelHead">
              <div>
                <h2>VPNGate catalog</h2>
                <p>{filteredNodes.length} visible routes · {summary.tested} tested · {summary.failed} failed</p>
              </div>
              {busy && <span className="busy"><Loader2 size={15} /> {busy}</span>}
            </div>
            <div className="tableWrap">
              <table>
                <thead>
                  <tr>
                    <th>Use</th>
                    <th>Fav</th>
                    <th>Status</th>
                    <th>Country</th>
                    <th>Endpoint</th>
                    <th>Proto</th>
                    <th>Type</th>
                    <th>Latency</th>
                    <th>Score</th>
                    <th>Speed</th>
                    <th>Load</th>
                    <th>Test</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredNodes.length === 0 && (
                    <tr>
                      <td className="emptyCell" colSpan={12}>No routes match the current filters.</td>
                    </tr>
                  )}
                  {filteredNodes.map((node) => (
                    <tr key={node.id} className={node.id === status?.active_node_id ? "activeRow" : ""}>
                      <td>
                        <button className="mini" aria-label={`Connect to ${node.id}`} disabled={routeControlsDisabled} onClick={() => connectNode(node.id)}>
                          {status?.connecting && status.connection.node_id === node.id ? "Switching…" : "Connect"}
                        </button>
                      </td>
                      <td>
                        <button
                          className={favorites.has(node.id) ? "star on" : "star"}
                          aria-label={`${favorites.has(node.id) ? "Remove" : "Add"} ${node.id} ${favorites.has(node.id) ? "from" : "to"} favorites`}
                          disabled={controlsDisabled}
                          onClick={() => toggleFavorite(node.id)}
                        >
                          <Star size={16} fill={favorites.has(node.id) ? "currentColor" : "none"} />
                        </button>
                      </td>
                      <td><span className={`pill ${node.status}`}>{node.status}</span></td>
                      <td><strong>{node.country_short || "-"}</strong><span>{node.country}</span></td>
                      <td><code>{node.remote_host}:{node.remote_port}</code><small>{node.id}</small></td>
                      <td>{node.proto}</td>
                      <td title={node.owner || undefined}>{node.ip_type || "-"}</td>
                      <td>{node.latency_ms ? `${node.latency_ms} ms` : node.ping ? `${node.ping} ms` : "-"}</td>
                      <td>{node.score}</td>
                      <td>{formatSpeed(node.speed)}</td>
                      <td>{node.sessions}</td>
                      <td><button className="mini ghost" aria-label={`Test ${node.id} over TCP`} disabled={controlsDisabled} onClick={() => testNode(node.id)}>TCP</button></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>

          <aside className="side">
            <div className="panel">
              <div className="panelHead compact">
                <h2>Routing Policy</h2>
              </div>
              <Field label="Mode">
                <select value={settings.route_mode} onChange={(event) => setSettings({ ...settings, route_mode: event.target.value as RouteMode })}>
                  <option value="auto">Auto</option>
                  <option value="fixed_country">Fixed country</option>
                  <option value="fixed_node">Fixed node</option>
                  <option value="favorites">Favorites</option>
                </select>
              </Field>
              <Field label="Country">
                <select value={settings.country || ""} onChange={(event) => setSettings({ ...settings, country: event.target.value })}>
                  <option value="">Any country</option>
                  {countryOptions.map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                </select>
              </Field>
              <Field label="Fixed node">
                <input value={settings.fixed_node_id} onChange={(event) => setSettings({ ...settings, fixed_node_id: event.target.value })} placeholder="Node ID" />
              </Field>
              <Field label="IP type">
                <select value={settings.routing_ip_type} onChange={(event) => setSettings({ ...settings, routing_ip_type: event.target.value as RouteIpType })}>
                  <option value="all">Any IP type</option>
                  <option value="residential">Residential / mobile</option>
                  <option value="hosting">Hosting / datacenter</option>
                </select>
              </Field>
              <label className="check"><input type="checkbox" checked={settings.connection_enabled} onChange={(event) => setSettings({ ...settings, connection_enabled: event.target.checked })} /> Enable auto connection</label>
              <label className="check"><input type="checkbox" checked={settings.fallback_to_any} onChange={(event) => setSettings({ ...settings, fallback_to_any: event.target.checked })} /> Fallback from favorites</label>
              <button className="primary wide" disabled={controlsDisabled} onClick={saveSettings}><Save size={16} /> Apply Settings</button>
            </div>

            <div className="panel logs">
              <div className="panelHead compact">
                <h2><Terminal size={16} /> Event Log</h2>
              </div>
              <div className="logList">
                {logs.length === 0 ? <p className="empty">No events yet.</p> : logs.map((log, idx) => (
                  <div className="log" key={`${log.ts}-${idx}`}>
                    <span className={`dot ${log.level.toLowerCase()}`}></span>
                    <div>
                      <strong>{log.module}</strong>
                      <p>{log.message}</p>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          </aside>
        </section>
      </main>
    </div>
  );
}

const TOR_COUNTRIES: Array<[string, string]> = [
  ["US", "United States"],
  ["CA", "Canada"],
  ["GB", "United Kingdom"],
  ["DE", "Germany"],
  ["FR", "France"],
  ["NL", "Netherlands"],
  ["SE", "Sweden"],
  ["CH", "Switzerland"],
  ["ES", "Spain"],
  ["JP", "Japan"],
  ["SG", "Singapore"],
  ["AU", "Australia"]
];

const CONNECTION_STEPS = [
  { at: 8, label: "Release" },
  { at: 24, label: "Prepare" },
  { at: 42, label: "Connect" },
  { at: 76, label: "Configure" },
  { at: 94, label: "Verify" }
] as const;

function ConnectionJourney({
  progress,
  connecting,
  onCancel,
  disabled
}: {
  progress: ConnectionProgress;
  connecting: boolean;
  onCancel: () => void;
  disabled: boolean;
}) {
  const stateClass = progress.phase === "failed" ? "failed" : progress.phase === "cancelled" ? "cancelled" : connecting ? "live" : "ready";
  const phaseLabel = progress.phase.replaceAll("_", " ");

  return (
    <section className={`connectionJourney ${stateClass}`} aria-live="polite">
      <div className="journeyHead">
        <div>
          <span className="eyebrow">Connection journey</span>
          <h2>{progress.label}</h2>
          <p>{progress.message}</p>
        </div>
        <div className="journeyState">
          {connecting ? <Loader2 size={16} /> : progress.phase === "failed" ? <Ban size={16} /> : <CheckCircle2 size={16} />}
          <span>{phaseLabel}</span>
          <strong>{progress.percent}%</strong>
        </div>
      </div>
      <div
        className="progressTrack"
        role="progressbar"
        aria-label={`Switching to ${progress.label}`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={progress.percent}
      >
        <span style={{ width: `${progress.percent}%` }} />
      </div>
      <div className="journeySteps">
        {CONNECTION_STEPS.map((step) => (
          <div className={progress.percent >= step.at ? "done" : ""} key={step.label}>
            <span>{progress.percent >= step.at ? <CheckCircle2 size={13} /> : null}</span>
            <small>{step.label}</small>
          </div>
        ))}
        <div className={progress.percent >= 100 ? "done" : ""}>
          <span>{progress.percent >= 100 ? <CheckCircle2 size={13} /> : null}</span>
          <small>Ready</small>
        </div>
      </div>
      {connecting && progress.cancellable ? (
        <button className="journeyCancel danger" disabled={disabled} onClick={onCancel}>
          <CircleStop size={15} /> Cancel task & use direct
        </button>
      ) : null}
    </section>
  );
}

function ProviderCard({
  icon,
  name,
  kind,
  description,
  active,
  available,
  unavailableReason,
  action,
  busy,
  onSelect,
  children
}: {
  icon: React.ReactNode;
  name: string;
  kind: string;
  description: string;
  active: boolean;
  available: boolean;
  unavailableReason?: string;
  action: string;
  busy: boolean;
  onSelect: () => void;
  children?: React.ReactNode;
}) {
  return (
    <article className={`providerCard ${active ? "active" : ""} ${available ? "" : "unavailable"}`}>
      <div className="providerTop">
        <div className="providerIcon">{icon}</div>
        <span className="providerKind">{kind}</span>
        {active ? <span className="activeFlag"><span /> ACTIVE</span> : null}
      </div>
      <h3>{name}</h3>
      <p>{description}</p>
      {children}
      {!available && unavailableReason ? <small className="providerError">{unavailableReason}</small> : null}
      <button className={active ? "providerAction active" : "providerAction"} disabled={busy || !available || active} onClick={onSelect}>
        {active ? "Current route" : action} <Navigation size={15} />
      </button>
    </article>
  );
}

function Metric({ icon, label, value, hint }: { icon: React.ReactNode; label: string; value: string; hint: string }) {
  return (
    <div className="metric">
      <div className="metricIcon">{icon}</div>
      <span>{label}</span>
      <strong>{value}</strong>
      <p>{hint}</p>
    </div>
  );
}

function Field({ label, children }: { label: string; children: React.ReactNode }) {
  const id = React.useId();
  const control = React.isValidElement(children)
    ? React.cloneElement(children as React.ReactElement<{ id?: string }>, { id })
    : children;

  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {control}
    </div>
  );
}

function formatSpeed(value: number) {
  if (!value || value <= 0) return "-";
  const mbps = value / 1_000_000;
  if (mbps >= 100) return `${Math.round(mbps)} Mbps`;
  if (mbps >= 1) return `${mbps.toFixed(1)} Mbps`;
  return `${Math.round(value / 1000)} Kbps`;
}

createRoot(document.getElementById("root")!).render(<App />);
