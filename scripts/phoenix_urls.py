"""Shared endpoint resolution for the Python QA scripts.

The Rust resolver treats ``config/endpoints.json`` as the source of truth and
lays ``PHOENIX_*`` environment variables on top. These scripts used to embed
host/port literals, so a second installation with a different topology probed
the wrong service (or, worse, an unrelated listener on the same port). Import
these helpers instead of building URLs by hand.
"""

import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def endpoints():
    path = Path(
        os.environ.get("PHOENIX_ENDPOINTS_FILE") or ROOT / "config/endpoints.json"
    )
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise SystemExit(f"Cannot read Phoenix endpoints config {path}: {error}") from error
    if not isinstance(data, dict):
        raise SystemExit(f"Phoenix endpoints config {path} must be a JSON object")
    return data


def _valid_port(value):
    return isinstance(value, int) and not isinstance(value, bool) and 1 <= value <= 65535


def host():
    value = os.environ.get("PHOENIX_HOST") or endpoints().get("host")
    if not isinstance(value, str) or not value.strip():
        raise SystemExit("Phoenix host is empty; set PHOENIX_HOST or fix config/endpoints.json")
    return value.strip()


def port(key, env_names):
    for name in env_names:
        raw = os.environ.get(name)
        if raw:
            try:
                value = int(raw)
            except ValueError as error:
                raise SystemExit(f"{name} must be a TCP port, got {raw!r}") from error
            if not _valid_port(value):
                raise SystemExit(f"{name} must be in 1..65535, got {value}")
            return value
    value = endpoints().get(key)
    if not _valid_port(value):
        raise SystemExit(f"config/endpoints.json has no valid '{key}' port")
    return value


def url(port_key, port_env_names, url_env_name):
    """HTTP base URL. An explicit *url_env_name* wins over host/port."""
    explicit = os.environ.get(url_env_name)
    if explicit:
        return explicit.rstrip("/")
    return f"http://{host()}:{port(port_key, port_env_names)}"
