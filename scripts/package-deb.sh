#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

VERSION="${VERSION:-$(awk -F\" '/^version = / {print $2; exit}' Cargo.toml)}"
ARCH="${ARCH:-$(dpkg --print-architecture 2>/dev/null || uname -m)}"
case "$ARCH" in
  x86_64) ARCH="amd64" ;;
  aarch64|arm64) ARCH="arm64" ;;
esac

PKG_NAME="vespero"
BUILD_DIR="$ROOT_DIR/target/deb/${PKG_NAME}_${VERSION}_${ARCH}"
OUT_DIR="$ROOT_DIR/target/deb"
DEB_PATH="$OUT_DIR/${PKG_NAME}_${VERSION}_${ARCH}.deb"
RELEASE_DEB_PATH="$OUT_DIR/${PKG_NAME}_${ARCH}.deb"

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "dpkg-deb is required to build a Debian package."
  exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required."
  exit 1
fi
if ! command -v npm >/dev/null 2>&1; then
  echo "npm is required."
  exit 1
fi

echo "Building React management console..."
if [ -f "$ROOT_DIR/web/package-lock.json" ]; then
  (cd "$ROOT_DIR/web" && npm ci && npm run build)
else
  (cd "$ROOT_DIR/web" && npm install && npm run build)
fi

echo "Building Rust release binary..."
cargo build --release --locked

rm -rf "$BUILD_DIR"
mkdir -p \
  "$BUILD_DIR/DEBIAN" \
  "$BUILD_DIR/opt/vespero/web" \
  "$BUILD_DIR/opt/vespero/data" \
  "$BUILD_DIR/lib/systemd/system" \
  "$BUILD_DIR/etc/default" \
  "$BUILD_DIR/usr/bin"

install -m 0755 "$ROOT_DIR/target/release/vespero" "$BUILD_DIR/opt/vespero/vespero"
cp -R "$ROOT_DIR/web/dist/." "$BUILD_DIR/opt/vespero/web/"
install -m 0644 "$ROOT_DIR/README.md" "$BUILD_DIR/opt/vespero/README.md"
install -m 0644 "$ROOT_DIR/systemd/vespero.service" "$BUILD_DIR/lib/systemd/system/vespero.service"
install -m 0600 "$ROOT_DIR/packaging/default.env" "$BUILD_DIR/etc/default/vespero"
ln -s /opt/vespero/vespero "$BUILD_DIR/usr/bin/vespero"

cat > "$BUILD_DIR/DEBIAN/control" <<EOF
Package: vespero
Version: ${VERSION}
Section: net
Priority: optional
Architecture: ${ARCH}
Maintainer: Véspero Maintainers <10758833+tianrking@users.noreply.github.com>
Depends: openvpn, tor, iproute2, iptables, ca-certificates, curl
Description: pluggable egress controller with a stable local proxy
 Véspero routes a fixed HTTP/SOCKS5 relay through Direct, VPNGate, or Tor
 exits selected from its web control plane and API.
EOF

cat > "$BUILD_DIR/DEBIAN/conffiles" <<'EOF'
/etc/default/vespero
EOF

cat > "$BUILD_DIR/DEBIAN/postinst" <<'EOF'
#!/usr/bin/env bash
set -e

CONFIG_FILE="/etc/default/vespero"
if grep -q '^VESPERO_TOKEN=__GENERATE_ON_INSTALL__$' "$CONFIG_FILE"; then
  if command -v openssl >/dev/null 2>&1; then
    TOKEN="$(openssl rand -hex 18)"
  else
    TOKEN="$(date +%s%N | sha256sum | awk '{print $1}' | cut -c1-36)"
  fi
  sed -i "s/^VESPERO_TOKEN=.*/VESPERO_TOKEN=${TOKEN}/" "$CONFIG_FILE"
  echo "Generated a control password in ${CONFIG_FILE}."
fi
chmod 0600 "$CONFIG_FILE"

mkdir -p /opt/vespero/data /opt/vespero/web
chmod 700 /opt/vespero/data || true

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  systemctl daemon-reload || true
  systemctl enable vespero.service >/dev/null 2>&1 || true
  systemctl restart vespero.service || true
else
  echo "systemd is not running; vespero.service was installed but not started."
fi

echo "Véspero installed."
echo "Control UI: http://127.0.0.1:18081"
echo "Relay:      socks5/http://127.0.0.1:19080"
echo "Config:     /etc/default/vespero"
EOF

cat > "$BUILD_DIR/DEBIAN/prerm" <<'EOF'
#!/usr/bin/env bash
set -e
if [ "${1:-}" = "remove" ] || [ "${1:-}" = "deconfigure" ]; then
  if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    systemctl stop vespero.service >/dev/null 2>&1 || true
  fi
fi
EOF

cat > "$BUILD_DIR/DEBIAN/postrm" <<'EOF'
#!/usr/bin/env bash
set -e
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  systemctl daemon-reload || true
fi
if [ "${1:-}" = "purge" ]; then
  rm -rf /opt/vespero
fi
EOF

chmod 0755 "$BUILD_DIR/DEBIAN/postinst" "$BUILD_DIR/DEBIAN/prerm" "$BUILD_DIR/DEBIAN/postrm"

mkdir -p "$OUT_DIR"
dpkg-deb --build "$BUILD_DIR" "$DEB_PATH"
cp "$DEB_PATH" "$RELEASE_DEB_PATH"
echo "$DEB_PATH"
echo "$RELEASE_DEB_PATH"
