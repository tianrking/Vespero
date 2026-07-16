#!/usr/bin/env bash
set -Eeuo pipefail

die() {
  printf 'LIVE ACCEPTANCE FAILED: %s\n' "$*" >&2
  exit 1
}

step() {
  printf '\n== %s ==\n' "$*"
}

need() {
  command -v "$1" >/dev/null 2>&1 || die "missing required command: $1"
}

[[ "$(uname -s)" == "Linux" ]] || die "this check requires Linux"
[[ "$(id -u)" == "0" ]] || die "run as root so process and TUN cleanup can be verified"

for command in curl ip jq openvpn ps systemctl tor; do
  need "$command"
done

DEFAULT_FILE="${VESPERO_DEFAULT_FILE:-/etc/default/vespero}"
if [[ -f "$DEFAULT_FILE" ]]; then
  set -a
  # shellcheck disable=SC1090
  . "$DEFAULT_FILE"
  set +a
fi

CONTROL="${VESPERO_CONTROL:-127.0.0.1:18081}"
RELAY="${VESPERO_RELAY:-127.0.0.1:19080}"
TOKEN="${VESPERO_TOKEN:-}"
TUN_DEVICE="${VESPERO_TUN:-vespero0}"
DATA_DIR="${VESPERO_DATA_DIR:-/var/lib/vespero}"
SCAN_LIMIT="${VESPERO_SCAN_LIMIT:-30}"
CONNECT_ATTEMPTS="${VESPERO_CONNECT_ATTEMPTS:-5}"
REQUEST_TIMEOUT="${VESPERO_REQUEST_TIMEOUT:-180}"
TOR_COUNTRY="${VESPERO_TOR_COUNTRY:-DE}"
IP_URL="${VESPERO_IP_URL:-https://api.ipify.org}"
HYSTERIA_ENV="${VESPERO_HYSTERIA_ENV:-/etc/hysteria-vespero/client.env}"
REQUIRE_HYSTERIA="${VESPERO_REQUIRE_HYSTERIA:-off}"
TMP_DIR="$(mktemp -d)"
JOURNAL_SINCE="$(date --iso-8601=seconds)"
RESTORE_DIRECT=1

auth_args=()
if [[ -n "$TOKEN" ]]; then
  auth_args=(-H "Authorization: Bearer $TOKEN")
fi

api() {
  local method="$1"
  local path="$2"
  local body="${3:-}"
  local args=(
    --fail-with-body --silent --show-error
    --connect-timeout 10 --max-time "$REQUEST_TIMEOUT"
    "${auth_args[@]}"
    -X "$method"
  )
  if [[ -n "$body" ]]; then
    args+=(-H 'Content-Type: application/json' --data "$body")
  fi
  curl "${args[@]}" "http://$CONTROL$path"
}

select_route() {
  api POST /api/egress/select "$1"
}

cleanup() {
  local status=$?
  trap - EXIT
  if [[ "$RESTORE_DIRECT" == "1" ]]; then
    select_route '{"provider":"direct"}' >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_DIR"
  exit "$status"
}
trap cleanup EXIT

public_ip() {
  local endpoint output
  for endpoint in "$IP_URL" https://ifconfig.me/ip https://icanhazip.com; do
    if output="$(curl --ipv4 --fail --silent --show-error --retry 1 --retry-all-errors \
      --connect-timeout 8 --max-time 15 "$@" "$endpoint" 2>/dev/null)"; then
      output="$(tr -d '\r\n' <<<"$output")"
      if [[ -n "$output" ]]; then
        printf '%s\n' "$output"
        return 0
      fi
    fi
  done
  return 1
}

relay_socks_ip() {
  public_ip --proxy "socks5h://$RELAY"
}

relay_http_ip() {
  public_ip --proxy "http://$RELAY"
}

assert_equal() {
  [[ "$1" == "$2" ]] || die "$3: expected '$1', got '$2'"
}

assert_different() {
  [[ "$1" != "$2" ]] || die "$3: both values were '$1'"
}

status_json() {
  api GET /api/status
}

assert_connected() {
  local provider="$1"
  local node_id="${2:-}"
  local snapshot
  snapshot="$(status_json)"
  jq -e --arg provider "$provider" \
    '.active_egress.provider == $provider
      and .egress_ready == true
      and .connecting == false
      and .connection.provider == $provider
      and .connection.phase == "connected"
      and .connection.percent == 100
      and .connection.cancellable == false' <<<"$snapshot" >/dev/null \
    || die "unexpected connected state: $(jq -c '{active_egress,egress_ready,connecting,connection}' <<<"$snapshot")"
  if [[ -n "$node_id" ]]; then
    jq -e --arg node "$node_id" \
      '.active_node_id == $node and .active_egress.node_id == $node and .connection.node_id == $node' \
      <<<"$snapshot" >/dev/null || die "connected node does not match $node_id"
  fi
}

main_pid() {
  systemctl show vespero.service --property MainPID --value
}

child_pids() {
  local command="$1"
  local parent
  parent="$(main_pid)"
  ps -eo pid=,ppid=,comm= | awk -v parent="$parent" -v command="$command" \
    '$2 == parent && $3 == command { print $1 }'
}

line_count() {
  awk 'NF { count++ } END { print count + 0 }'
}

assert_vpngate_runtime() {
  local openvpn_pids tor_count pid_file_pid
  openvpn_pids="$(child_pids openvpn)"
  assert_equal "1" "$(line_count <<<"$openvpn_pids")" "managed OpenVPN process count"
  tor_count="$(child_pids tor | line_count)"
  assert_equal "0" "$tor_count" "managed Tor process count while VPNGate is active"
  ip link show "$TUN_DEVICE" >/dev/null 2>&1 || die "TUN device $TUN_DEVICE is absent"
  [[ -s "$DATA_DIR/openvpn.pid" ]] || die "OpenVPN PID file is absent"
  pid_file_pid="$(tr -d '\r\n' <"$DATA_DIR/openvpn.pid")"
  assert_equal "$openvpn_pids" "$pid_file_pid" "OpenVPN PID file"
}

assert_tor_runtime() {
  assert_equal "0" "$(child_pids openvpn | line_count)" "managed OpenVPN process count while Tor is active"
  assert_equal "1" "$(child_pids tor | line_count)" "managed Tor process count"
  ! ip link show "$TUN_DEVICE" >/dev/null 2>&1 || die "stale TUN device $TUN_DEVICE remains under Tor"
  [[ ! -e "$DATA_DIR/openvpn.pid" ]] || die "stale OpenVPN PID file remains under Tor"
}

assert_direct_cleanup() {
  assert_connected direct
  assert_equal "0" "$(child_pids openvpn | line_count)" "managed OpenVPN process count under Direct"
  assert_equal "0" "$(child_pids tor | line_count)" "managed Tor process count under Direct"
  ! ip link show "$TUN_DEVICE" >/dev/null 2>&1 || die "stale TUN device $TUN_DEVICE remains under Direct"
  [[ ! -e "$DATA_DIR/openvpn.pid" ]] || die "stale OpenVPN PID file remains under Direct"
  api GET /api/health | jq -e '.ok == true and .relay.ok == true and .egress.ready == true' >/dev/null \
    || die "health check failed under Direct"
}

verify_relay_exit() {
  local mode="$1"
  local socks_ip http_ip api_ip exit_json
  socks_ip="$(relay_socks_ip)"
  http_ip="$(relay_http_ip)"
  exit_json="$(api GET /api/exit_ip)"
  jq -e '.ok == true and (.ip | type == "string") and (.ip | length > 0)' <<<"$exit_json" >/dev/null \
    || die "exit IP API did not return a verified address: $exit_json"
  api_ip="$(jq -r '.ip' <<<"$exit_json")"
  case "$mode" in
    direct)
      assert_equal "$DIRECT_IP" "$socks_ip" "Direct SOCKS5 relay exit"
      assert_equal "$DIRECT_IP" "$http_ip" "Direct HTTP relay exit"
      assert_equal "$DIRECT_IP" "$api_ip" "Direct /api/exit_ip result"
      ;;
    fixed)
      assert_different "$DIRECT_IP" "$socks_ip" "selected exit and direct VPS exit"
      assert_equal "$socks_ip" "$http_ip" "fixed SOCKS5 and HTTP relay exits"
      assert_equal "$socks_ip" "$api_ip" "fixed relay and /api/exit_ip results"
      ;;
    rotating)
      # Tor can assign a different circuit (and therefore a different exit)
      # to every TCP connection. Each surface must be non-Direct, but the
      # addresses are not required to be identical.
      assert_different "$DIRECT_IP" "$socks_ip" "rotating SOCKS5 exit and direct VPS exit"
      assert_different "$DIRECT_IP" "$http_ip" "rotating HTTP exit and direct VPS exit"
      assert_different "$DIRECT_IP" "$api_ip" "rotating API exit and direct VPS exit"
      assert_equal "$TOR_COUNTRY" "$(geo_country "$socks_ip")" "rotating SOCKS5 exit country"
      assert_equal "$TOR_COUNTRY" "$(geo_country "$http_ip")" "rotating HTTP exit country"
      assert_equal "$TOR_COUNTRY" "$(geo_country "$api_ip")" "rotating API exit country"
      ;;
    *) die "unknown relay verification mode: $mode" ;;
  esac
  printf '%s\n' "$socks_ip"
}

start_background_select() {
  local body="$1"
  local name="$2"
  BG_BODY="$TMP_DIR/$name.body"
  BG_CODE="$TMP_DIR/$name.code"
  curl --silent --show-error --connect-timeout 10 --max-time "$REQUEST_TIMEOUT" \
    "${auth_args[@]}" -H 'Content-Type: application/json' \
    -o "$BG_BODY" -w '%{http_code}' \
    -X POST "http://$CONTROL/api/egress/select" --data "$body" >"$BG_CODE" &
  BG_PID=$!
}

wait_for_connecting() {
  local provider="$1"
  local process_pid="$2"
  local snapshot
  for _ in $(seq 1 240); do
    snapshot="$(status_json 2>/dev/null || true)"
    if jq -e --arg provider "$provider" \
      '.connecting == true and .connection.provider == $provider and .connection.cancellable == true' \
      <<<"$snapshot" >/dev/null 2>&1; then
      printf 'observed operation=%s phase=%s percent=%s%%\n' \
        "$(jq -r '.connection.operation_id' <<<"$snapshot")" \
        "$(jq -r '.connection.phase' <<<"$snapshot")" \
        "$(jq -r '.connection.percent' <<<"$snapshot")"
      return 0
    fi
    if ! kill -0 "$process_pid" 2>/dev/null; then
      wait "$process_pid" || true
      die "$provider request completed before a cancellable transition was observed: $(cat "$BG_BODY" 2>/dev/null || true)"
    fi
    sleep 0.05
  done
  die "timed out waiting for a cancellable $provider transition"
}

finish_background_request() {
  local expected_code="$1"
  wait "$BG_PID" || die "background request transport failed"
  local code
  code="$(cat "$BG_CODE")"
  assert_equal "$expected_code" "$code" "background request HTTP status"
}

assert_background_cancelled() {
  finish_background_request 409
  jq -e '.ok == false and .cancelled == true' "$BG_BODY" >/dev/null \
    || die "superseded request did not report cancellation: $(cat "$BG_BODY")"
}

geo_country() {
  local ip="$1"
  curl --ipv4 --fail --silent --show-error --retry 3 --retry-all-errors \
    --connect-timeout 10 --max-time 30 "https://ipwho.is/$ip" | jq -r '.country_code'
}

hysteria_exit_ip() {
  [[ -f "$HYSTERIA_ENV" ]] || die "Hysteria2 client environment is absent: $HYSTERIA_ENV"
  # shellcheck disable=SC1090
  . "$HYSTERIA_ENV"
  : "${HYSTERIA_VESPERO_SERVER:?missing HYSTERIA_VESPERO_SERVER}"
  : "${HYSTERIA_VESPERO_AUTH:?missing HYSTERIA_VESPERO_AUTH}"
  : "${HYSTERIA_VESPERO_OBFS:?missing HYSTERIA_VESPERO_OBFS}"
  [[ "$HYSTERIA_VESPERO_SERVER" =~ ^[A-Za-z0-9.:-]+$ ]] || die "unsafe Hysteria2 server value"
  [[ "$HYSTERIA_VESPERO_AUTH" =~ ^[A-Za-z0-9._~=-]+$ ]] || die "unsafe Hysteria2 auth value"
  [[ "$HYSTERIA_VESPERO_OBFS" =~ ^[A-Za-z0-9._~=-]+$ ]] || die "unsafe Hysteria2 obfs value"

  local listen="${VESPERO_HYSTERIA_TEST_LISTEN:-127.0.0.1:19182}"
  local sni="${HYSTERIA_VESPERO_SERVER%%:*}"
  local config="$TMP_DIR/hysteria-client.yaml"
  cat >"$config" <<EOF
server: $HYSTERIA_VESPERO_SERVER
auth: $HYSTERIA_VESPERO_AUTH
tls:
  sni: $sni
  insecure: true
obfs:
  type: salamander
  salamander:
    password: $HYSTERIA_VESPERO_OBFS
socks5:
  listen: $listen
EOF

  hysteria client --config "$config" >"$TMP_DIR/hysteria-client.log" 2>&1 &
  local client_pid=$!
  local exit_ip=""
  for _ in $(seq 1 40); do
    if ! kill -0 "$client_pid" 2>/dev/null; then
      cat "$TMP_DIR/hysteria-client.log" >&2
      die "Hysteria2 client exited before its SOCKS5 listener was ready"
    fi
    exit_ip="$(public_ip --proxy "socks5h://$listen" 2>/dev/null || true)"
    [[ -n "$exit_ip" ]] && break
    sleep 0.25
  done
  kill "$client_pid" 2>/dev/null || true
  wait "$client_pid" 2>/dev/null || true
  [[ -n "$exit_ip" ]] || {
    cat "$TMP_DIR/hysteria-client.log" >&2
    die "Hysteria2 path did not return an exit IP"
  }
  printf '%s\n' "$exit_ip"
}

step "service and API baseline"
assert_equal active "$(systemctl is-active vespero.service)" "Véspero service"
MAIN_PID="$(main_pid)"
[[ "$MAIN_PID" =~ ^[1-9][0-9]*$ ]] || die "Véspero service has no live MainPID"
api GET /api/status | tee "$TMP_DIR/baseline.json" | jq '{active_egress,egress_ready,connecting,connection,node_count}'
api GET /api/providers | tee "$TMP_DIR/providers.json" | jq .
jq -e '.providers | map(.id) | sort == ["direct","tor","vpngate"]' "$TMP_DIR/providers.json" >/dev/null \
  || die "provider registry is incomplete"
jq -e '.providers[] | select(.id == "tor") | .available == true' "$TMP_DIR/providers.json" >/dev/null \
  || die "Tor provider is unavailable"
jq -e '.providers[] | select(.id == "vpngate") | .available == true' "$TMP_DIR/providers.json" >/dev/null \
  || die "VPNGate provider is unavailable"

step "force a clean Direct baseline"
select_route '{"provider":"direct"}' | jq .
assert_direct_cleanup
DIRECT_IP="$(public_ip)"
DIRECT_RELAY_IP="$(verify_relay_exit direct)"
printf 'direct exit: %s\n' "$DIRECT_RELAY_IP"

step "refresh and preflight VPNGate TCP candidates"
if ! api POST /api/refresh | tee "$TMP_DIR/refresh.json" | jq .; then
  printf 'catalog refresh failed; testing the cached catalog\n' >&2
fi
api GET /api/nodes >"$TMP_DIR/nodes.json"
jq --argjson limit "$SCAN_LIMIT" \
  '{ids: [.nodes | map(select(.proto == "tcp")) | sort_by(-.score) | .[:$limit][] | .id]}' \
  "$TMP_DIR/nodes.json" >"$TMP_DIR/scan-request.json"
[[ "$(jq '.ids | length' "$TMP_DIR/scan-request.json")" -gt 0 ]] || die "no VPNGate TCP candidates are available"
api POST /api/test_nodes "$(cat "$TMP_DIR/scan-request.json")" | tee "$TMP_DIR/scan.json" | jq \
  '{tested,available,reachable:[.results[] | select(.ok) | .id]}'
mapfile -t CANDIDATES < <(jq -r '.results[] | select(.ok) | .id' "$TMP_DIR/scan.json" | head -n "$CONNECT_ATTEMPTS")
[[ "${#CANDIDATES[@]}" -gt 0 ]] || die "no reachable VPNGate TCP candidate was found"

step "establish and verify a real VPNGate exit"
SELECTED_NODE=""
for node_id in "${CANDIDATES[@]}"; do
  printf 'trying %s\n' "$node_id"
  body="$(jq -nc --arg id "$node_id" '{provider:"vpngate",node_id:$id}')"
  if select_route "$body" >"$TMP_DIR/vpngate-connect.json" 2>"$TMP_DIR/vpngate-connect.err"; then
    SELECTED_NODE="$node_id"
    jq . "$TMP_DIR/vpngate-connect.json"
    break
  fi
  cat "$TMP_DIR/vpngate-connect.err" >&2
done
[[ -n "$SELECTED_NODE" ]] || die "no preflighted VPNGate candidate established a tunnel"
assert_connected vpngate "$SELECTED_NODE"
assert_vpngate_runtime
VPNGATE_IP="$(verify_relay_exit fixed)"
printf 'VPNGate node: %s\nVPNGate exit: %s\n' "$SELECTED_NODE" "$VPNGATE_IP"

step "preempt a live Tor transition with the selected VPNGate route"
tor_body="$(jq -nc --arg country "$TOR_COUNTRY" '{provider:"tor",country:$country}')"
start_background_select "$tor_body" preempt-tor
wait_for_connecting tor "$BG_PID"
vpngate_body="$(jq -nc --arg id "$SELECTED_NODE" '{provider:"vpngate",node_id:$id}')"
select_route "$vpngate_body" | jq .
assert_background_cancelled
assert_connected vpngate "$SELECTED_NODE"
assert_vpngate_runtime
assert_equal "$VPNGATE_IP" "$(verify_relay_exit fixed)" "VPNGate exit after preemption"

step "cancel an in-flight switch and return to Direct"
start_background_select "$tor_body" cancel-tor
wait_for_connecting tor "$BG_PID"
select_route '{"provider":"direct"}' | jq .
assert_background_cancelled
assert_direct_cleanup
assert_equal "$DIRECT_IP" "$(verify_relay_exit direct)" "Direct exit after cancellation"

step "establish and verify a country-constrained Tor exit"
start_background_select "$tor_body" tor-success
wait_for_connecting tor "$BG_PID"
finish_background_request 200
jq -e '.ok == true and .active.provider == "tor"' "$BG_BODY" >/dev/null \
  || die "Tor selection response was not successful: $(cat "$BG_BODY")"
assert_connected tor
assert_tor_runtime
TOR_IP="$(verify_relay_exit rotating)"
TOR_ACTUAL_COUNTRY="$(geo_country "$TOR_IP")"
assert_equal "$TOR_COUNTRY" "$TOR_ACTUAL_COUNTRY" "Tor exit country"
printf 'Tor exit: %s (%s)\n' "$TOR_IP" "$TOR_ACTUAL_COUNTRY"

step "verify Hysteria2 -> Véspero -> selected exit"
if [[ -f "$HYSTERIA_ENV" ]]; then
  HYSTERIA_TOR_IP="$(hysteria_exit_ip)"
  assert_different "$DIRECT_IP" "$HYSTERIA_TOR_IP" "Hysteria2 Tor exit and direct VPS exit"
  HYSTERIA_TOR_COUNTRY="$(geo_country "$HYSTERIA_TOR_IP")"
  assert_equal "$TOR_COUNTRY" "$HYSTERIA_TOR_COUNTRY" "Hysteria2 Tor exit country"
  printf 'Hysteria2/Tor exit: %s (%s)\n' "$HYSTERIA_TOR_IP" "$HYSTERIA_TOR_COUNTRY"
  select_route '{"provider":"direct"}' >/dev/null
  assert_direct_cleanup
  HYSTERIA_DIRECT_IP="$(hysteria_exit_ip)"
  assert_equal "$DIRECT_IP" "$HYSTERIA_DIRECT_IP" "Hysteria2 Direct exit"
  printf 'Hysteria2/Direct exit: %s\n' "$HYSTERIA_DIRECT_IP"
elif [[ "$REQUIRE_HYSTERIA" == "on" ]]; then
  die "Hysteria2 verification was required but $HYSTERIA_ENV is absent"
else
  printf 'skipped: %s is absent (set VESPERO_REQUIRE_HYSTERIA=on to make this fatal)\n' "$HYSTERIA_ENV"
  select_route '{"provider":"direct"}' >/dev/null
  assert_direct_cleanup
fi

step "residual-process, TUN, journal, and service checks"
assert_direct_cleanup
assert_equal active "$(systemctl is-active vespero.service)" "Véspero service after acceptance"
if systemctl cat hysteria-vespero.service >/dev/null 2>&1; then
  assert_equal active "$(systemctl is-active hysteria-vespero.service)" "Hysteria2 ingress service"
fi
TUN_BUSY_COUNT="$(journalctl -u vespero.service --since "$JOURNAL_SINCE" --no-pager -o cat \
  | grep -Ec 'ERR_OVPN_TUN_(BUSY|NOT_AVAILABLE)|Device or resource busy' || true)"
assert_equal "0" "$TUN_BUSY_COUNT" "TUN busy errors during acceptance"
RESTORE_DIRECT=0

step "live acceptance passed"
printf 'Direct=%s VPNGate=%s Tor=%s\n' "$DIRECT_IP" "$VPNGATE_IP" "$TOR_IP"
printf 'Final route=Direct; managed OpenVPN=0; managed Tor=0; TUN=%s absent\n' "$TUN_DEVICE"
