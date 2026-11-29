#!/usr/bin/env bash
# One-command local PC setup for Phoenix (frontend + backend + standalone SurrealDB).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$REPO_ROOT"
# One source of truth for the listener address: config/endpoints.json with
# PHOENIX_HOST / PHOENIX_PORT / PHOENIX_URL overrides (HC-01).
. "$REPO_ROOT/scripts/phoenix-endpoints.sh"
PHOENIX_URL="$(phoenix_url)"
export PHOENIX_URL

NO_LAUNCH=0
SKIP_FRONTEND=0
for arg in "$@"; do
  case "$arg" in
    --no-launch) NO_LAUNCH=1 ;;
    --skip-frontend) SKIP_FRONTEND=1 ;;
  esac
done

step() { printf '\n\033[36m==> %s\033[0m\n' "$1"; }
require_tool() {
  if ! command -v "$1" >/dev/null 2>&1; then
    printf '\033[31mMissing required tool "%s". %s\033[0m\n' "$1" "$2" >&2
    exit 1
  fi
}

step "Checking prerequisites"
require_tool cargo "Install Rust: download rustup-init from https://rustup.rs, verify its SHA-256 against the checksum shown there, then run it - or use your platform package manager"
if [ "$SKIP_FRONTEND" -eq 0 ]; then
  require_tool node "Install Node.js 24+ from https://nodejs.org/"
  if ! command -v pnpm >/dev/null 2>&1; then
    if command -v corepack >/dev/null 2>&1; then
      corepack enable pnpm
    else
      require_tool pnpm "Install pnpm: npm install -g pnpm"
    fi
  fi
fi

step "Bootstrapping local configuration files"
for pair in ".env.example:.env" "phoenix.toml.example:phoenix.toml"; do
  src="${pair%%:*}"
  dst="${pair##*:}"
  if [ ! -f "$dst" ]; then
    cp "$src" "$dst"
    printf 'Created %s from %s\n' "$dst" "$src"
  else
    printf 'Keeping existing %s\n' "$dst"
  fi
done

# The operator model configuration lives in Phoenix home (the one file
# operators edit for provider/default-model/budget choices).
OPERATOR_HOME="${PHOENIX_HOME:-${APPDATA:-$HOME/.config}/phoenix}"
mkdir -p "$OPERATOR_HOME"
if [ ! -f "$OPERATOR_HOME/operator.toml" ]; then
  cp config/operator/models.example.toml "$OPERATOR_HOME/operator.toml"
  printf 'Created %s/operator.toml from config/operator/models.example.toml\n' "$OPERATOR_HOME"
else
  printf 'Keeping existing %s/operator.toml\n' "$OPERATOR_HOME"
fi

if [ "$SKIP_FRONTEND" -eq 0 ]; then
  step "Installing and building frontend (frontend/dist)"
  pnpm --dir frontend install --frozen-lockfile
  pnpm --dir frontend build
fi

step "Building & installing Phoenix backend (standalone SurrealDB server)"
mkdir -p "$REPO_ROOT/.tmp"
export TMPDIR="$REPO_ROOT/.tmp"
export CARGO_TARGET_DIR="$REPO_ROOT/target"
cargo install --path crates/hosts/phoenix-cli --locked --force

step "Running health check (phoenix doctor)"
phoenix doctor || true

if [ "$NO_LAUNCH" -eq 0 ]; then
  step "Installing & starting always-on self-healing service"
  phoenix service install || true

  step "Waiting for backend & SurrealDB at ${PHOENIX_URL}/api/health"
  ready=0
  for _ in $(seq 1 30); do
    if curl -fsS "${PHOENIX_URL}/api/health" >/dev/null 2>&1; then
      ready=1
      break
    fi
    sleep 1
  done

  if [ "$ready" -eq 1 ]; then
    printf '\n\033[32mPhoenix is running (always-on service active) at %s\033[0m\n' "$PHOENIX_URL"
    if command -v xdg-open >/dev/null 2>&1; then
      xdg-open "$PHOENIX_URL" >/dev/null 2>&1 || true
    elif command -v open >/dev/null 2>&1; then
      open "$PHOENIX_URL" >/dev/null 2>&1 || true
    fi
  else
    printf '\033[33mServer did not answer within 30s; run "phoenix service status" or "phoenix".\033[0m\n'
  fi
else
  printf '\n\033[32mPhoenix is installed and ready!\033[0m\n'
  printf '  - Always-on service: phoenix service install\n'
  printf '  - Web UI:            %s\n' "$PHOENIX_URL"
  printf '  - CLI TUI:           phoenix tui\n'
fi
