#!/usr/bin/env bash
# One-line binary installer for Phoenix on macOS and Linux.
# Usage: curl -fsSL https://raw.githubusercontent.com/itsPremkumar/phoenix/main/install.sh | sh
set -euo pipefail

REPO="itsPremkumar/phoenix"
INSTALL_DIR="${PHOENIX_INSTALL_DIR:-${HOME}/.local/bin}"
CONFIG_DIR="${PHOENIX_CONFIG_DIR:-${HOME}/.config/phoenix}"
# Bootstrap defaults only; operators can override without editing the script.
PHOENIX_HOST="${PHOENIX_HOST:-127.0.0.1}"
PHOENIX_PORT="${PHOENIX_PORT:-8181}"
PHOENIX_URL="${PHOENIX_URL:-http://${PHOENIX_HOST}:${PHOENIX_PORT}}"

OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"

case "${OS}-${ARCH}" in
  linux-x86_64)   TARGET="x86_64-unknown-linux-gnu" ;;
  darwin-arm64)   TARGET="aarch64-apple-darwin" ;;
  darwin-x86_64)  TARGET="x86_64-apple-darwin" ;;
  *)
    echo "Unsupported platform: ${OS}-${ARCH}. Build from source using ./setup.sh" >&2
    exit 1
    ;;
esac

ASSET="phoenix-${TARGET}.tar.gz"
mkdir -p "$INSTALL_DIR" "$CONFIG_DIR"

echo "==> Fetching latest Phoenix release for ${TARGET}..."
TAG="$(curl -fsSL "https://api.github.com/repos/${REPO}/releases/latest" | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)"
if [ -z "$TAG" ]; then
  echo "Could not determine latest release. Build from source with ./setup.sh" >&2
  exit 1
fi

URL="https://github.com/${REPO}/releases/download/${TAG}/${ASSET}"
TMP_TAR="$(mktemp)"
curl -fsSL "$URL" -o "$TMP_TAR"
tar -xzf "$TMP_TAR" -C "$INSTALL_DIR"
rm -f "$TMP_TAR"
chmod +x "${INSTALL_DIR}/phoenix" || true

for pair in "phoenix.toml.example:phoenix.toml" "llm.example.yaml:llm.yaml" ".env.example:.env"; do
  src="${pair%%:*}"
  dst="${pair##*:}"
  if [ ! -f "${CONFIG_DIR}/${dst}" ]; then
    curl -fsSL "https://raw.githubusercontent.com/${REPO}/main/${src}" -o "${CONFIG_DIR}/${dst}"
  fi
done

echo ""
echo "Phoenix ${TAG} installed to ${INSTALL_DIR}/phoenix"
echo "==> Installing & starting always-on self-healing service..."
"${INSTALL_DIR}/phoenix" service install || true

for _ in $(seq 1 30); do
  if curl -fsS "${PHOENIX_URL}/api/health" >/dev/null 2>&1; then
    echo "Phoenix is running at ${PHOENIX_URL}"
    if command -v xdg-open >/dev/null 2>&1; then
      xdg-open "${PHOENIX_URL}" >/dev/null 2>&1 || true
    elif command -v open >/dev/null 2>&1; then
      open "${PHOENIX_URL}" >/dev/null 2>&1 || true
    fi
    break
  fi
  sleep 1
done
