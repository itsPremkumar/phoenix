"""Probe every Phoenix surface and report what actually works.

The point is evidence: a feature is "working" when the probe does the thing, not when
its flag is on. The probe is read-only — it runs the operator's own commands and asks
the running service about itself — so it can be run against a live installation.

    python scripts/probe_capabilities.py [--json out.json]

It is the starting point for `phoenix capabilities`, the command the plan
(docs/CAPABILITY_PLAN.md, phase 0) turns into a gate: every row has to read working,
or off on purpose with a named reason.
"""

import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

PHOENIX = os.environ.get("PHOENIX_BIN") or str(
    Path.home() / "AppData" / "Roaming" / "phoenix" / "bin" / "phoenix.exe"
)
from phoenix_urls import url

BASE = url("phoenix", ("PHOENIX_PORT",), "PHOENIX_URL")

CLI_PROBES = [
    ("features", ["features"]),
    ("doctor", ["doctor"]),
    ("models", ["models", "list"]),
    ("plugins", ["plugins", "list"]),
    ("mcp", ["mcp", "list"]),
    ("threads", ["threads", "list"]),
    ("sessions", ["sessions", "list"]),
    ("jobs", ["jobs", "list"]),
    ("automations", ["automations", "list"]),
    ("kanban", ["kanban", "list"]),
    ("board", ["board", "list"]),
    ("skills", ["skills", "list"]),
    ("memory", ["memory", "list"]),
    ("artifacts", ["artifacts", "list"]),
    ("effects", ["effects", "list"]),
    ("estop", ["estop", "status"]),
    ("audit", ["audit", "list"]),
    ("evolution", ["evolution", "list"]),
    ("queue", ["queue", "thr_477de1ea-0f09-5aeb-8000-000000000000", "--list"]),
    ("captures", ["captures", "list"]),
    ("recipe", ["recipe", "list"]),
    ("worktree", ["worktree", "list"]),
    ("checkpoint", ["checkpoint", "list"]),
    ("sandbox", ["sandbox", "status"]),
    ("service", ["service", "status"]),
    ("tray", ["tray", "--status"]),
]

API_PROBES = [
    ("api/features", "/api/features"),
    ("api/ops/status", "/api/ops/status"),
    ("api/ops/readiness", "/api/ops/readiness"),
    ("api/ops/runtime", "/api/ops/runtime"),
    ("api/ops/resources", "/api/ops/resources"),
    ("api/ops/event-loop", "/api/ops/event-loop"),
    ("api/ops/integration-health", "/api/ops/integration-health"),
    ("api/ops/reliability", "/api/ops/reliability"),
    ("api/ops/advice", "/api/ops/advice"),
    ("api/system/vitals", "/api/system/vitals"),
    ("api/system/capabilities", "/api/system/capabilities"),
    ("api/system/history", "/api/system/history"),
    ("api/system/alerts", "/api/system/alerts"),
    ("api/system/processes", "/api/system/processes"),
    ("api/threads", "/v1/threads"),
    ("api/goals", "/api/goals"),
    ("api/proactive/candidates", "/api/proactive/candidates"),
    ("api/memory/records", "/api/memory/records"),
    ("api/automations", "/api/automations"),
    ("api/console/stats", "/api/console/stats"),
    ("api/file-write-intents", "/api/file-write-intents"),
    ("api/runs", "/api/runs"),
    ("api/ops/execution-modes", "/api/ops/execution-modes"),
    ("api/intelligence/forecast", "/api/intelligence/forecast"),
    ("api/brain/files", "/api/brain/files"),
]


def run_cli(args):
    started = time.time()
    try:
        done = subprocess.run(
            [PHOENIX, *args], capture_output=True, text=True, timeout=90
        )
    except subprocess.TimeoutExpired:
        return "HANG", 90.0, "did not finish in 90s"
    elapsed = time.time() - started
    output = (done.stdout + done.stderr).strip()
    first = output.splitlines()[-1][:120] if output else ""
    if done.returncode == 0:
        return "ok", elapsed, first
    lowered = output.lower()
    if "unrecognized subcommand" in lowered or "unexpected argument" in lowered:
        return "NO-SUCH-CMD", elapsed, first
    if "the local datastore is in use by another process" in lowered:
        return "STORE-LOCKED", elapsed, first
    if "not enabled" in lowered:
        return "OFF", elapsed, first
    return "FAIL", elapsed, first


def run_api(path):
    started = time.time()
    try:
        with urllib.request.urlopen(BASE + path, timeout=30) as response:
            body = response.read()
            return f"ok ({response.status})", time.time() - started, f"{len(body)} bytes"
    except urllib.error.HTTPError as error:
        detail = error.read().decode(errors="replace")[:120]
        if "not enabled" in detail:
            return "OFF", time.time() - started, detail
        return f"HTTP {error.code}", time.time() - started, detail
    except Exception as error:  # noqa: BLE001
        return "FAIL", time.time() - started, f"{type(error).__name__}: {str(error)[:80]}"


def main():
    write_json = None
    if "--json" in sys.argv:
        write_json = sys.argv[sys.argv.index("--json") + 1]

    results = {"cli": [], "api": []}
    for label, args in CLI_PROBES:
        status, elapsed, detail = run_cli(args)
        results["cli"].append((label, status, elapsed, detail))
        print(f"cli  {label:<22} {status:<12} {elapsed:>6.1f}s  {detail}", flush=True)
    for label, path in API_PROBES:
        status, elapsed, detail = run_api(path)
        results["api"].append((label, status, elapsed, detail))
        print(f"api  {label:<22} {status:<12} {elapsed:>6.1f}s  {detail}", flush=True)

    if write_json:
        Path(write_json).write_text(json.dumps(results, indent=2), encoding="utf-8")

    everything = results["cli"] + results["api"]
    not_clean = [row for row in everything if not row[1].startswith("ok")]
    print(f"\n{len(everything)} probes, {len(not_clean)} not clean")
    for row in not_clean:
        print(f"  {row[1]:<12} {row[0]}")
    return 0 if not not_clean else 1


if __name__ == "__main__":
    sys.exit(main())
