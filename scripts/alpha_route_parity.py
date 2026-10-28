#!/usr/bin/env python3
"""Generate the Alpha → Phoenix route registration ledger.

Boots Alpha's FastAPI application, walks its route table, and joins every route against the
ledger in ``contracts/alpha-parity.yaml``. This compares method/path registrations only;
it does not prove behavioral, authorization, response, persistence, or lifecycle parity.

Usage::

    python scripts/alpha_route_parity.py --alpha <alpha-backend-dir> --phoenix <phoenix-dir>

The Alpha side needs Alpha's own virtual environment (its dependencies are not vendored here).
The Phoenix side is read from the source, so no build is required.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from collections import Counter
from pathlib import Path

# Phoenix's route registrations look like `.route("/api/threads", get(handler))`, optionally
# spanning several lines and chaining several methods.
PHOENIX_ROUTE = re.compile(r'\.route\(\s*"(?P<path>[^"]+)"')
PHOENIX_METHOD = re.compile(r'(?<![a-zA-Z_])(get|post|put|patch|delete)\(')

# Route families that Phoenix retires on purpose, with the reason recorded in the plan.
RETIRED_PREFIXES = {
    "/api/webhooks/github": "GitHub App webhooks need a deployed GitHub App; deferred",
    "/api/graph": "LangGraph graph execution is replaced by the Phoenix pipeline",
    "/api/gateway/api/commands": "duplicate mount of /api/commands; canonicalised to one prefix",
    "/api/gateway/enterprise": "duplicate mount of /api/enterprise; canonicalised to one prefix",
}

# The parity core: route families Phoenix must reach functional parity on. Everything else is
# Tier B (extended) unless it is explicitly retired above.
TIER_A_PREFIXES = (
    "/api/agents",
    "/api/approvals",
    "/api/auth",
    "/api/bots",
    "/api/commands",
    "/api/company/status",
    "/api/company/kpis",
    "/api/company/kanban",
    "/api/company/attendance",
    "/api/company/production-line",
    "/api/companies",
    "/api/continuation",
    "/api/credentials",
    "/api/features",
    "/api/goals",
    "/api/groups",
    "/api/health",
    "/api/input-polish",
    "/api/memory",
    "/api/messages",
    "/api/models",
    "/api/notifications",
    "/api/ops",
    "/api/plugins",
    "/api/policy",
    "/api/projects",
    "/api/runs",
    "/api/security",
    "/api/skills",
    "/api/suggestions",
    "/api/swarm",
    "/api/threads",
    "/api/tokens",
    "/api/tools",
    "/api/usage",
    "/api/user-profile",
    "/api/v1/auth",
    "/api/workflows",
)


def tier_for(path: str) -> str:
    """Classify an Alpha route into the parity tier it belongs to."""
    for prefix in RETIRED_PREFIXES:
        if path.startswith(prefix):
            return "retired"
    if any(path.startswith(prefix) for prefix in TIER_A_PREFIXES):
        return "A"
    return "B"


def alpha_routes(alpha_dir: Path) -> list[tuple[str, str]]:
    """Boot Alpha and return its ``(method, path)`` pairs."""
    sys.path.insert(0, str(alpha_dir))
    from app.gateway.app import create_app  # noqa: E402

    app = create_app()
    routes: list[tuple[str, str]] = []
    for route in app.routes:
        path = getattr(route, "path", None)
        methods = getattr(route, "methods", None)
        if path and methods:
            for method in sorted(methods):
                if method in ("HEAD", "OPTIONS"):
                    continue
                routes.append((method, path))
        elif path and "WebSocketRoute" in type(route).__name__:
            routes.append(("WS", path))
    return routes


def phoenix_routes(phoenix_dir: Path) -> list[tuple[str, str]]:
    """Read Phoenix's registered routes from the source.

    The route head is extracted with balanced-paren matching so a chained
    ``.route("/x", get(a).post(b))`` contributes both methods exactly once.
    """
    routes: list[tuple[str, str]] = []
    api_dir = phoenix_dir / "crates" / "phoenix-api" / "src"
    for source in sorted(api_dir.rglob("*.rs")):
        text = source.read_text(encoding="utf-8", errors="replace")
        for match in PHOENIX_ROUTE.finditer(text):
            path = match.group("path")
            head = _balanced_head(text, match.end())
            for method in PHOENIX_METHOD.findall(head):
                routes.append((method.upper(), path))
    return routes


def _balanced_head(text: str, start: int) -> str:
    """Return the argument text of a call whose opening paren is before ``start``."""
    depth = 1
    index = start
    while index < len(text) and depth > 0:
        char = text[index]
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
        index += 1
    return text[start : index - 1]


def normalise(path: str) -> str:
    """Collapse parameter names so `/a/{id}` and `/a/{thread_id}` compare equal."""
    return re.sub(r"\{[^}]+\}", "{}", path)


def write_ledger(
    alpha: list[tuple[str, str]],
    phoenix_keys: set[tuple[str, str]],
    path: Path,
) -> None:
    """Write the syntactic route-registration ledger.

    Each row records whether Phoenix registers a matching method and path. A match is not
    evidence that the implementation is behaviorally equivalent.
    """
    lines = [
        "# Alpha route parity ledger.",
        "#",
        "# Generated by scripts/alpha_route_parity.py --write-ledger.",
        "#",
        "# tier:   A = parity core, B = extended, retired = deliberately not ported.",
        "# status: registered = a Phoenix method/path registration exists; pending = not registered.",
        "# registered does not prove behavior, authorization, response, storage, or lifecycle parity.",
        "#",
        "# Each row: - method | alpha path | tier | status | phase",
        "",
    ]
    tiers: dict[str, int] = {"A": 0, "B": 0, "retired": 0}
    covered_by_tier: dict[str, int] = {"A": 0, "B": 0, "retired": 0}
    for method, api_path in sorted(alpha, key=lambda item: (item[1], item[0])):
        tier = tier_for(api_path)
        tiers[tier] += 1
        covered = (method, normalise(api_path)) in phoenix_keys
        if covered:
            covered_by_tier[tier] += 1
        status = "registered" if covered else "pending"
        phase = "1" if tier == "A" and not covered else ""
        suffix = f" | {phase}" if phase else ""
        lines.append(f"- {method} | {api_path} | {tier} | {status}{suffix}")
    lines.append("")
    lines.append("# Totals")
    for tier in ("A", "B", "retired"):
        lines.append(
            f"# tier {tier}: {tiers[tier]} routes, {covered_by_tier[tier]} registered"
        )
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--alpha", type=Path, required=True, help="Alpha backend directory")
    parser.add_argument("--phoenix", type=Path, required=True, help="Phoenix workspace directory")
    parser.add_argument("--json", action="store_true", help="emit the report as JSON")
    parser.add_argument(
        "--write-ledger",
        type=Path,
        default=None,
        help="write the route parity ledger to this path",
    )
    args = parser.parse_args()

    alpha = alpha_routes(args.alpha)
    phoenix = phoenix_routes(args.phoenix)

    alpha_keys = {(method, normalise(path)) for method, path in alpha}
    phoenix_keys = {(method, normalise(path)) for method, path in phoenix}

    covered = alpha_keys & phoenix_keys
    missing = alpha_keys - phoenix_keys
    extra = phoenix_keys - alpha_keys

    retired = set()
    for method, path in missing:
        for prefix, reason in RETIRED_PREFIXES.items():
            if path.startswith(prefix):
                retired.add((method, path))

    if args.write_ledger:
        write_ledger(alpha, phoenix_keys, args.write_ledger)

    report = {
        "alpha_routes": len(alpha_keys),
        "phoenix_routes": len(phoenix_keys),
        "covered": len(covered),
        "missing": len(missing),
        "retired": len(retired),
        "coverage_percent": round(100.0 * len(covered) / max(1, len(alpha_keys)), 1),
        "missing_by_prefix": Counter(
            path.split("/")[2] if path.startswith("/api/") and len(path.split("/")) > 2 else path
            for _method, path in missing
        ).most_common(),
        "phoenix_only": sorted(f"{method} {path}" for method, path in extra),
        "missing_sample": sorted(f"{method} {path}" for method, path in missing)[:80],
    }

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(f"Alpha routes:    {report['alpha_routes']}")
        print(f"Phoenix routes:  {report['phoenix_routes']}")
        print(f"Covered:         {report['covered']} ({report['coverage_percent']}%)")
        print(f"Missing:         {report['missing']} (of which {report['retired']} retired)")
        print("\nLargest missing families:")
        for prefix, count in report["missing_by_prefix"][:25]:
            print(f"  {prefix:<28} {count}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
