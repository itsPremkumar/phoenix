"""Compare what the runtime serves with what the relay serves.

For each candidate path, ask the runtime directly (``<phoenix-url>/api<path>``)
and the relay (``<dev-ui-url>/api<path>``), resolved from config/endpoints.json
with the usual PHOENIX_* overrides. A path the runtime answers and the relay does not is a
relay bug; a path neither answers is a missing backend route (or a call site
pointing at an API that does not exist).
"""

import urllib.error
import urllib.request

from phoenix_urls import url

RUNTIME = url("phoenix", ("PHOENIX_PORT",), "PHOENIX_URL") + "/api"
RELAY = url("dev_ui", ("PHOENIX_DEV_UI_PORT",), "PHOENIX_DEV_UI_URL") + "/api"

PATHS = [
    "/commands/execute",
    "/commands/auto-trigger",
    "/groups/tree",
    "/plan-mode/mode",
    "/policy/policies",
    "/supervision/fleet",
    "/multimodal/capabilities",
    "/war-rooms/trigger-policy",
    "/scheduled-tasks/blueprints",
    "/models/free/catalog",
    "/notifications",
    "/apex/status",
]


def probe(base: str, path: str, method: str = "GET"):
    request = urllib.request.Request(base + path, method=method, headers={"Accept": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return response.status, response.read()[:160].decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read()[:160].decode("utf-8", "replace")
    except Exception as error:  # noqa: BLE001 - reported
        return 0, str(error)


print(f"{'path':<32} {'runtime':<22} {'relay':<22}")
for path in PATHS:
    r_status, r_body = probe(RUNTIME, path)
    l_status, l_body = probe(RELAY, path)
    print(f"{path:<32} {r_status} {r_body.strip()[:40]:<18} {l_status} {l_body.strip()[:40]:<18}")

print("\nPOST probes (405 on GET means the route exists for another method):")
for path in ["/commands/execute", "/models/free/probe", "/models/providers/configure", "/enterprise/heartbeat"]:
    r_status, r_body = probe(RUNTIME, path, "POST")
    l_status, l_body = probe(RELAY, path, "POST")
    print(f"{path:<32} runtime {r_status} {r_body.strip()[:60]}  |  relay {l_status} {l_body.strip()[:60]}")
