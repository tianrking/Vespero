#!/usr/bin/env bash
set -euo pipefail

CONTROL_ADDR="${VESPERO_E2E_CONTROL:-127.0.0.1:18091}"
RELAY_ADDR="${VESPERO_E2E_RELAY:-127.0.0.1:19091}"
TOR_SOCKS_ADDR="${VESPERO_E2E_TOR_SOCKS:-127.0.0.1:19051}"
DATA_DIR="${VESPERO_E2E_DATA_DIR:-/tmp/vespero-e2e}"
WEB_DIR="${VESPERO_E2E_WEB_DIR:-$(pwd)/web/dist}"
BINARY="${VESPERO_E2E_BINARY:-$(pwd)/target/debug/vespero}"
TOKEN="${VESPERO_E2E_TOKEN:-vespero-e2e-token}"
IP_URL="${VESPERO_E2E_IP_URL:-https://api.ipify.org}"
TOR_COUNTRY="${VESPERO_E2E_TOR_COUNTRY:-DE}"
VPNGATE_NODE="${VESPERO_E2E_VPNGATE_NODE:-}"
VPNGATE_ATTEMPTS="${VESPERO_E2E_VPNGATE_ATTEMPTS:-5}"
PID_FILE="$DATA_DIR/vespero.pid"
LOG_FILE="$DATA_DIR/vespero.log"

die() {
  printf 'E2E FAILED: %s\n' "$*" >&2
  exit 1
}

api() {
  local path="$1"
  shift
  curl --fail-with-body --silent --show-error --max-time 180 \
    -H "Authorization: Bearer $TOKEN" \
    "$@" "http://$CONTROL_ADDR$path"
}

public_ip() {
  curl --ipv4 --fail --silent --show-error --retry 2 --retry-all-errors \
    --connect-timeout 10 --max-time 30 \
    "$@" "$IP_URL" | tr -d '\r\n'
}

geo_country() {
  curl --ipv4 --fail --silent --show-error --retry 2 --max-time 30 \
    "https://ipwho.is/$1" | jq --raw-output '.country_code'
}

assert_equal() {
  [[ "$1" == "$2" ]] || die "$3: expected '$1', got '$2'"
}

assert_different() {
  [[ "$1" != "$2" ]] || die "$3: both values were '$1'"
}

cleanup() {
  if [[ -f "$PID_FILE" ]]; then
    local pid
    pid="$(cat "$PID_FILE")"
    pkill -P "$pid" 2>/dev/null || true
    kill "$pid" 2>/dev/null || true
  fi
}

for command in curl jq tor openvpn; do
  command -v "$command" >/dev/null || die "missing required command: $command"
done
[[ "$(id -u)" == "0" ]] || die "run as root so OpenVPN can create the TUN device"
[[ -x "$BINARY" ]] || die "Véspero binary is not executable: $BINARY"
case "$DATA_DIR" in
  /tmp/vespero-e2e*) ;;
  *) die "test data directory must stay under /tmp/vespero-e2e*" ;;
esac

trap cleanup EXIT
rm -rf "$DATA_DIR"
mkdir -p "$DATA_DIR"

env \
  VESPERO_CONTROL="$CONTROL_ADDR" \
  VESPERO_RELAY="$RELAY_ADDR" \
  VESPERO_DATA_DIR="$DATA_DIR" \
  VESPERO_WEB_DIR="$WEB_DIR" \
  VESPERO_TUN=vespero0 \
  VESPERO_TOKEN="$TOKEN" \
  VESPERO_REFRESH_SECONDS=3600 \
  VESPERO_CONNECT_TIMEOUT_SECONDS=40 \
  VESPERO_DEEP_PROBE=off \
  VESPERO_ENRICH_ENABLED=off \
  VESPERO_OPENVPN_CMD=openvpn \
  VESPERO_TOR_CMD=tor \
  VESPERO_TOR_SOCKS="$TOR_SOCKS_ADDR" \
  VESPERO_TOR_BOOTSTRAP_TIMEOUT_SECONDS=150 \
  RUST_LOG=vespero=debug \
  "$BINARY" >"$LOG_FILE" 2>&1 &
echo $! >"$PID_FILE"

for _ in {1..50}; do
  if api /api/status >/dev/null 2>&1; then
    break
  fi
  sleep 0.2
done

api /api/status
printf '\n'

if [[ "${VESPERO_E2E_SKIP_DIRECT:-0}" != "1" ]]; then
  direct_host_ip="$(public_ip)"
  direct_http_ip="$(public_ip --proxy "http://$RELAY_ADDR")"
  direct_socks_ip="$(public_ip --socks5-hostname "$RELAY_ADDR")"
  printf 'DIRECT_HOST_IP=%s\n' "$direct_host_ip"
  printf 'DIRECT_HTTP_IP=%s\n' "$direct_http_ip"
  printf 'DIRECT_SOCKS_IP=%s\n' "$direct_socks_ip"
  assert_equal "$direct_host_ip" "$direct_http_ip" "Direct HTTP exit"
  assert_equal "$direct_host_ip" "$direct_socks_ip" "Direct SOCKS5 exit"
fi

if [[ "${VESPERO_E2E_FULL:-0}" == "1" ]]; then
  [[ "${VESPERO_E2E_SKIP_DIRECT:-0}" != "1" ]] || die "full mode requires the Direct checks"

  tor_auto_response="$(api /api/egress/select \
    --request POST --header 'Content-Type: application/json' \
    --data '{"provider":"tor"}')"
  tor_auto_ip="$(public_ip --socks5-hostname "$RELAY_ADDR")"
  printf 'TOR_AUTO_RESPONSE=%s\n' "$tor_auto_response"
  printf 'TOR_AUTO_IP=%s\n' "$tor_auto_ip"
  assert_different "$direct_host_ip" "$tor_auto_ip" "Tor automatic exit"

  tor_country_body="$(jq --null-input --compact-output --arg country "$TOR_COUNTRY" \
    '{provider:"tor", country:$country}')"
  tor_country_response="$(api /api/egress/select \
    --request POST --header 'Content-Type: application/json' \
    --data "$tor_country_body")"
  tor_country_ip="$(public_ip --socks5-hostname "$RELAY_ADDR")"
  tor_country_http_ip="$(public_ip --proxy "http://$RELAY_ADDR")"
  tor_socks_country="$(geo_country "$tor_country_ip")"
  tor_http_country="$(geo_country "$tor_country_http_ip")"
  printf 'TOR_COUNTRY_RESPONSE=%s\n' "$tor_country_response"
  printf 'TOR_COUNTRY_SOCKS_IP=%s\n' "$tor_country_ip"
  printf 'TOR_COUNTRY_HTTP_IP=%s\n' "$tor_country_http_ip"
  printf 'TOR_SOCKS_COUNTRY_ACTUAL=%s\n' "$tor_socks_country"
  printf 'TOR_HTTP_COUNTRY_ACTUAL=%s\n' "$tor_http_country"
  assert_different "$direct_host_ip" "$tor_country_ip" "Tor country SOCKS5 exit"
  assert_different "$direct_host_ip" "$tor_country_http_ip" "Tor country HTTP exit"
  assert_equal "$TOR_COUNTRY" "$tor_socks_country" "Tor SOCKS5 requested country"
  assert_equal "$TOR_COUNTRY" "$tor_http_country" "Tor HTTP requested country"

  api /api/egress/select \
    --request POST --header 'Content-Type: application/json' \
    --data '{"provider":"direct"}' >/dev/null

  for _ in {1..20}; do
    node_count="$(api /api/status | jq '.node_count')"
    [[ "$node_count" -gt 0 ]] && break
    sleep 0.5
  done
  for attempt in {1..3}; do
    [[ "${node_count:-0}" -gt 0 ]] && break
    printf 'VPNGATE_REFRESH_ATTEMPT=%s\n' "$attempt"
    if api /api/refresh --request POST >/dev/null; then
      node_count="$(api /api/status | jq '.node_count')"
    fi
    sleep 1
  done
  [[ "${node_count:-0}" -gt 0 ]] || die "VPNGate catalog did not load"

  nodes_json="$(api /api/nodes)"
  if [[ -n "$VPNGATE_NODE" ]]; then
    selected_country="$(jq --raw-output --arg id "$VPNGATE_NODE" \
      '.nodes[] | select(.id == $id) | .country_short' <<<"$nodes_json")"
    [[ -n "$selected_country" ]] || die "VPNGate node not found: $VPNGATE_NODE"
    candidates=("$VPNGATE_NODE"$'\t'"$selected_country")
  else
    mapfile -t candidates < <(jq --raw-output --argjson limit "$VPNGATE_ATTEMPTS" \
      '.nodes | map(select(.proto == "tcp")) | sort_by(-.score) | .[:$limit][] | [.id, .country_short] | @tsv' \
      <<<"$nodes_json")
  fi

  connected_node=""
  connected_country=""
  for candidate in "${candidates[@]}"; do
    IFS=$'\t' read -r node_id node_country <<<"$candidate"
    body="$(jq --null-input --compact-output --arg id "$node_id" \
      '{provider:"vpngate", node_id:$id}')"
    printf 'VPNGATE_TRY=%s\n' "$node_id"
    if response="$(api /api/egress/select \
      --request POST --header 'Content-Type: application/json' \
      --data "$body" 2>&1)"; then
      connected_node="$node_id"
      connected_country="$node_country"
      printf 'VPNGATE_RESPONSE=%s\n' "$response"
      break
    fi
    printf 'VPNGATE_REJECTED=%s\n' "$response" >&2
  done
  [[ -n "$connected_node" ]] || die "no VPNGate candidate established a tunnel"

  vpngate_socks_ip="$(public_ip --socks5-hostname "$RELAY_ADDR")"
  vpngate_http_ip="$(public_ip --proxy "http://$RELAY_ADDR")"
  vpngate_actual_country="$(geo_country "$vpngate_socks_ip")"
  printf 'VPNGATE_NODE=%s\n' "$connected_node"
  printf 'VPNGATE_SOCKS_IP=%s\n' "$vpngate_socks_ip"
  printf 'VPNGATE_HTTP_IP=%s\n' "$vpngate_http_ip"
  printf 'VPNGATE_COUNTRY_ACTUAL=%s\n' "$vpngate_actual_country"
  assert_different "$direct_host_ip" "$vpngate_socks_ip" "VPNGate exit"
  assert_equal "$vpngate_socks_ip" "$vpngate_http_ip" "VPNGate HTTP/SOCKS5 exit"
  assert_equal "$connected_country" "$vpngate_actual_country" "VPNGate selected country"

  api /api/egress/select \
    --request POST --header 'Content-Type: application/json' \
    --data '{"provider":"direct"}' >/dev/null
  restored_http_ip="$(public_ip --proxy "http://$RELAY_ADDR")"
  restored_socks_ip="$(public_ip --socks5-hostname "$RELAY_ADDR")"
  printf 'RESTORED_HTTP_IP=%s\n' "$restored_http_ip"
  printf 'RESTORED_SOCKS_IP=%s\n' "$restored_socks_ip"
  assert_equal "$direct_host_ip" "$restored_http_ip" "restored Direct HTTP exit"
  assert_equal "$direct_host_ip" "$restored_socks_ip" "restored Direct SOCKS5 exit"
  printf 'E2E_RESULT=PASS\n'
fi

if [[ "${VESPERO_E2E_HOLD:-0}" == "1" ]]; then
  printf 'PID=%s\nLOG=%s\n' "$(cat "$PID_FILE")" "$LOG_FILE"
  wait "$(cat "$PID_FILE")"
fi
