#!/usr/bin/env bash
# One-line binary installer for Phoenix on macOS and Linux.
# Usage: PHOENIX_REPO_SLUG=owner/repo sh -c "$(curl -fsSL <raw-installer-url>)"
# The repository slug comes from config/repo.json (source checkout) or the
# PHOENIX_REPO_SLUG override (curl-piped installs); it is never embedded here.
set -euo pipefail

REPO="${PHOENIX_REPO_SLUG:-}"
if [ -z "$REPO" ]; then
  for candidate in "config/repo.json" "$(cd "$(dirname "$0")" && pwd)/config/repo.json"; do
    if [ -f "$candidate" ]; then
      REPO="$(grep -o '"slug"[[:space:]]*:[[:space:]]*"[^"]*"' "$candidate" |
        head -n 1 | sed 's/.*"slug"[[:space:]]*:[[:space:]]*"//; s/"$//')"
      break
    fi
  done
fi
if [ -z "$REPO" ]; then
  echo "Phoenix repository slug is unknown. Set PHOENIX_REPO_SLUG to owner/repo (e.g. your fork)." >&2
  exit 1
fi
INSTALL_DIR="${PHOENIX_INSTALL_DIR:-${HOME}/.local/bin}"
CONFIG_DIR="${PHOENIX_CONFIG_DIR:-${HOME}/.config/phoenix}"
# Bootstrap defaults only; operators can override without editing the script.
# When run from a source checkout, prefer canonical config/endpoints.json.
ENDPOINTS_FILE=""
for candidate in "config/endpoints.json" "$(cd "$(dirname "$0")" && pwd)/config/endpoints.json"; do
  if [ -f "$candidate" ]; then ENDPOINTS_FILE="$candidate"; break; fi
done
DEFAULT_HOST="127.0.0.1"
DEFAULT_PORT="8181"
if [ -n "$ENDPOINTS_FILE" ]; then
  DEFAULT_HOST="$(grep -o '"host"[[:space:]]*:[[:space:]]*"[^"]*"' "$ENDPOINTS_FILE" | head -n 1 | sed 's/.*"host"[[:space:]]*:[[:space:]]*"//; s/"$//')"
  DEFAULT_HOST="${DEFAULT_HOST:-127.0.0.1}"
  DEFAULT_PORT="$(grep -o '"phoenix"[[:space:]]*:[[:space:]]*[0-9]*' "$ENDPOINTS_FILE" | head -n 1 | grep -o '[0-9]*$')"
  DEFAULT_PORT="${DEFAULT_PORT:-8181}"
fi
PHOENIX_HOST="${PHOENIX_HOST:-$DEFAULT_HOST}"
PHOENIX_PORT="${PHOENIX_PORT:-$DEFAULT_PORT}"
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

for pair in "phoenix.toml.example:phoenix.toml" ".env.example:.env"; do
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
