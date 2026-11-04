"""Report duplicate (method, path) route registrations in the phoenix-api crate.

Each `.route("<path>", <chain>)` is parsed for the HTTP methods named in the
chain (get/post/put/delete/patch/any). Paths are absolute `/api/...` strings in
this crate, so a duplicate pair means two routers mount the same endpoint and
axum will panic at startup.
"""

import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path("crates/hosts/phoenix-api/src")
METHOD_RE = re.compile(r"\b(get|post|put|delete|patch|any)\s*\(")
ROUTE_RE = re.compile(r"\.route\(\s*\"([^\"]+)\"\s*,\s*(.+?)\)\s*$", re.S)

registrations = defaultdict(list)

for path in sorted(ROOT.rglob("*.rs")):
    text = path.read_text(encoding="utf-8", errors="replace")
    # Balance-aware scan: find ".route(" then walk to the matching close paren.
    for match in re.finditer(r"\.route\s*\(", text):
        start = match.end()
        depth = 1
        i = start
        while i < len(text) and depth:
            ch = text[i]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            i += 1
        call = text[start : i - 1]
        # First argument is the path literal.
        literal = re.match(r'\s*"([^"]+)"\s*,', call)
        if not literal:
            continue
        route_path = literal.group(1)
        chain = call[literal.end() :]
        methods = {m.group(1) for m in METHOD_RE.finditer(chain)}
        if not methods:
            methods = {"any"}
        line = text.count("\n", 0, match.start()) + 1
        for method in methods:
            registrations[(method, route_path)].append(f"{path}:{line}")

duplicates = {key: sites for key, sites in registrations.items() if len(sites) > 1}
if not duplicates:
    print("no duplicate (method, path) registrations found")
    sys.exit(0)

for (method, route_path), sites in sorted(duplicates.items()):
    print(f"{method.upper():6} {route_path}")
    for site in sites:
        print(f"        {site}")
print(f"\n{len(duplicates)} duplicated endpoint(s)")
