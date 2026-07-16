#!/usr/bin/env bash
set -euo pipefail

if [[ "$#" -eq 0 ]]; then
  echo "usage: $0 PACKAGE..." >&2
  exit 2
fi

APT_OPTIONS=(
  -o Acquire::Retries=5
  -o Acquire::ForceIPv4=true
  -o Acquire::http::Timeout=30
  -o Acquire::https::Timeout=30
)

# GitHub's arm64 runners periodically cannot reach ports.ubuntu.com over HTTP.
# Hosted runners already include CA certificates, so prefer HTTPS before the
# first index refresh. On amd64 this is a no-op because archive/security URLs
# do not match.
sudo find /etc/apt -type f \( -name "*.list" -o -name "*.sources" \) \
  -exec sed -i "s|http://ports.ubuntu.com|https://ports.ubuntu.com|g" {} +

apt_update() {
  sudo apt-get "${APT_OPTIONS[@]}" update
}

apt_update
for attempt in 1 2 3; do
  if sudo apt-get "${APT_OPTIONS[@]}" install --fix-missing -y "$@"; then
    exit 0
  fi

  if [[ "$attempt" -eq 3 ]]; then
    echo "APT install failed after $attempt attempts" >&2
    exit 1
  fi

  apt_update || true
  sleep "$((attempt * 5))"
done
