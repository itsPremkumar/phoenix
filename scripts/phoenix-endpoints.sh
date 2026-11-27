#!/usr/bin/env bash
# Shared URL derivation for Phoenix shell scripts. Source it; it defines:
#   phoenix_host            - host from PHOENIX_HOST or config/endpoints.json
#   phoenix_phoenix_port    - port from PHOENIX_PORT or config/endpoints.json
#   phoenix_url             - PHOENIX_URL, else http://<host>:<port>
# No topology literal lives in the callers; the config file is the source of truth.
# This file is intentionally POSIX-shell compatible and needs no node/python.

_phoenix_endpoints_root() {
  cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd
}

_phoenix_endpoints_file() {
  if [ -n "${PHOENIX_ENDPOINTS_FILE:-}" ]; then
    printf '%s' "$PHOENIX_ENDPOINTS_FILE"
  elif [ -f "config/endpoints.json" ]; then
    printf '%s' "config/endpoints.json"
  else
    printf '%s' "$(_phoenix_endpoints_root)/config/endpoints.json"
  fi
}

_phoenix_endpoints_value() {
  key="$1"
  file="$(_phoenix_endpoints_file)"
  [ -f "$file" ] || return 0
  grep -o "\"$key\"[[:space:]]*:[[:space:]]*[^,}]*" "$file" 2>/dev/null |
    head -n 1 |
    sed 's/.*:[[:space:]]*//' |
    tr -d '"[:space:]'
}

phoenix_host() {
  if [ -n "${PHOENIX_HOST:-}" ]; then
    printf '%s' "$PHOENIX_HOST"
  else
    _phoenix_endpoints_value host
  fi
}

phoenix_phoenix_port() {
  if [ -n "${PHOENIX_PORT:-}" ]; then
    printf '%s' "$PHOENIX_PORT"
  else
    _phoenix_endpoints_value phoenix
  fi
}

phoenix_url() {
  if [ -n "${PHOENIX_URL:-}" ]; then
    printf '%s' "${PHOENIX_URL%/}"
  else
    printf 'http://%s:%s' "$(phoenix_host)" "$(phoenix_phoenix_port)"
  fi
}
