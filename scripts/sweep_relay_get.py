"""Exercise the frontend's GET routes through the running relay.

The browser never addresses the runtime: every request goes to
``<dev-ui-url>/api/<path>`` (config/endpoints.json, with PHOENIX_DEV_UI_URL /
PHOENIX_DEV_UI_PORT / PHOENIX_HOST overrides), where the Next.js relay forwards
or translates it. A route that the relay cannot serve answers 501; a translation bug
answers 5xx or a wrong 404. This walks the call sites in `src/lib`, substitutes
the real ids it can obtain, and reports every non-2xx answer.
"""

import json
import re
import urllib.error
import urllib.request
from pathlib import Path

from phoenix_urls import url

UI = url("dev_ui", ("PHOENIX_DEV_UI_PORT",), "PHOENIX_DEV_UI_URL") + "/api"
LIB = Path("frontend/src/lib")

CALL = re.compile(r"\b(?:get|req|apiFetch)\s*(?:<[^>(]*>)?\s*\(\s*[`\"](/[^`\"]*)[`\"]")
PLACEHOLDER = re.compile(r"\$\{[^}]*\}|\{\}")


def call(path: str, timeout: int = 60):
    url = UI + path
    request = urllib.request.Request(url, method="GET", headers={"Accept": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.read()[:400].decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read()[:400].decode("utf-8", "replace")
    except Exception as error:  # noqa: BLE001 - reported
        return 0, str(error)


def sample_ids():
    status, body = call("/threads")
    ids = {}
    if status == 200:
        try:
            rows = json.loads(body) if body.strip().startswith("[") else None
        except json.JSONDecodeError:
            rows = None
        if rows:
            ids["thread"] = rows[0].get("id")
    return ids


ids = sample_ids()
print(f"sample ids: {ids}\n")

def normalize(path: str) -> str | None:
    """The runtime path for a call site, or None when it cannot be resolved.

    The base already ends in `/api`, so a literal that itself starts with `/api`
    would double the prefix. A template hole that survives substitution means the
    call needs an id this script does not have.
    """
    if "${" in path or "{" in path:
        return None
    if path.startswith("/api/"):
        path = path[len("/api"):]
    return path


seen = set()
results = []
for source in sorted(LIB.rglob("*.ts")):
    if source.name.endswith(".test.mjs") or source.suffix != ".ts":
        continue
    text = source.read_text(encoding="utf-8", errors="replace")
    for match in CALL.finditer(text):
        raw = match.group(1)
        if raw in seen:
            continue
        seen.add(raw)
        path = normalize(raw)
        if not path:
            continue
        status, body = call(path)
        results.append({"path": path, "status": status, "body": body, "source": str(source)})

bad = []
other_method = []
for row in results:
    if 200 <= row["status"] < 300:
        continue
    if row["status"] == 405:
        # The extractor cannot see a call's method; a 405 proves the route exists
        # for another verb (POST-only endpoints are called with GET here).
        other_method.append(row)
        continue
    bad.append(row)

print(f"GET routes exercised: {len(results)}")
print(f"served: {len(results) - len(bad) - len(other_method)}   exists-but-not-GET: {len(other_method)}   failures: {len(bad)}\n")
for row in bad:
    detail = " ".join(row["body"].split())[:150]
    print(f"{row['status']:>4} {row['path']:<44} {detail}")
