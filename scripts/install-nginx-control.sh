#!/usr/bin/env bash
set -euo pipefail

if [ "$(id -u)" != "0" ]; then
  echo "Run as root: sudo VESPERO_PUBLIC_PORT=18443 bash scripts/install-nginx-control.sh control.example.com"
  exit 1
fi

DOMAIN="${1:-${VESPERO_PUBLIC_DOMAIN:-}}"
PUBLIC_PORT="${VESPERO_PUBLIC_PORT:-18443}"
CERT_NAME="${VESPERO_CERT_NAME:-$DOMAIN}"
UPSTREAM="${VESPERO_CONTROL_UPSTREAM:-127.0.0.1:18081}"
CONFIG_FILE="/etc/nginx/conf.d/vespero-control.conf"

if [[ ! "$DOMAIN" =~ ^[A-Za-z0-9.-]+$ ]] || [[ "$DOMAIN" != *.* ]]; then
  echo "A valid public domain is required."
  exit 1
fi
if [[ ! "$CERT_NAME" =~ ^[A-Za-z0-9.-]+$ ]]; then
  echo "VESPERO_CERT_NAME is invalid."
  exit 1
fi
if [[ ! "$PUBLIC_PORT" =~ ^[0-9]+$ ]] || ((PUBLIC_PORT < 1 || PUBLIC_PORT > 65535)); then
  echo "VESPERO_PUBLIC_PORT must be between 1 and 65535."
  exit 1
fi
if [[ ! "$UPSTREAM" =~ ^127\.0\.0\.1:[0-9]+$ ]]; then
  echo "VESPERO_CONTROL_UPSTREAM must be a loopback IPv4 address and port."
  exit 1
fi
if ! command -v nginx >/dev/null 2>&1; then
  echo "nginx is required."
  exit 1
fi

CERT_DIR="/etc/letsencrypt/live/$CERT_NAME"
if [ ! -r "$CERT_DIR/fullchain.pem" ] || [ ! -r "$CERT_DIR/privkey.pem" ]; then
  echo "TLS certificate not found in $CERT_DIR."
  exit 1
fi
if ! curl -fsS --max-time 5 "http://$UPSTREAM/" >/dev/null; then
  echo "Vespero control plane is not reachable at $UPSTREAM."
  exit 1
fi

TEMP_FILE="$(mktemp /tmp/vespero-nginx.XXXXXX)"
BACKUP_FILE=""
cleanup() { rm -f "$TEMP_FILE"; }
trap cleanup EXIT

cat >"$TEMP_FILE" <<EOF
limit_req_zone \$binary_remote_addr zone=vespero_control_rate:10m rate=20r/s;
limit_conn_zone \$binary_remote_addr zone=vespero_control_conn:10m;

upstream vespero_control_backend {
    zone vespero_control_backend 64k;
    server $UPSTREAM;
    keepalive 16;
}

server {
    listen $PUBLIC_PORT ssl;
    listen [::]:$PUBLIC_PORT ssl;
    http2 on;
    server_name $DOMAIN;
    server_tokens off;

    ssl_certificate $CERT_DIR/fullchain.pem;
    ssl_certificate_key $CERT_DIR/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_session_cache shared:vespero_control_tls:10m;
    ssl_session_timeout 1d;
    ssl_session_tickets off;

    add_header X-Content-Type-Options nosniff always;
    add_header X-Frame-Options DENY always;
    add_header Referrer-Policy strict-origin-when-cross-origin always;
    add_header Permissions-Policy "camera=(), microphone=(), geolocation=()" always;

    access_log /var/log/nginx/vespero-control.access.log;
    error_log /var/log/nginx/vespero-control.error.log warn;
    client_max_body_size 64k;
    limit_req_status 429;
    limit_conn_status 429;

    location / {
        limit_req zone=vespero_control_rate burst=60 nodelay;
        limit_conn vespero_control_conn 20;

        proxy_pass http://vespero_control_backend;
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header Connection "";
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
        proxy_connect_timeout 2s;
        proxy_send_timeout 180s;
        proxy_read_timeout 180s;
        proxy_no_cache 1;
    }
}
EOF

if [ -f "$CONFIG_FILE" ]; then
  BACKUP_FILE="${CONFIG_FILE}.bak.$(date +%s)"
  cp -a "$CONFIG_FILE" "$BACKUP_FILE"
fi
install -m 0644 "$TEMP_FILE" "$CONFIG_FILE"

rollback() {
  if [ -n "$BACKUP_FILE" ]; then
    cp -a "$BACKUP_FILE" "$CONFIG_FILE"
  else
    rm -f "$CONFIG_FILE"
  fi
}

if ! nginx -t; then
  rollback
  echo "nginx validation failed; the previous configuration was restored."
  exit 1
fi
if ! systemctl reload nginx; then
  rollback
  nginx -t && systemctl reload nginx || true
  echo "nginx reload failed; the previous configuration was restored."
  exit 1
fi

echo "Vespero public control plane: https://${DOMAIN}:${PUBLIC_PORT}"
echo "The relay remains private at 127.0.0.1:19080."
