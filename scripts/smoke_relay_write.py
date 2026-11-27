"""End-to-end smoke test through the Next.js relay.

A GET sweep only proves the routes exist. This drives one real state transition
through the browser's own address (``<dev-ui-url>/api/...``, from
config/endpoints.json) and checks that the runtime persisted it: create a
proactive candidate, read it back from the agenda, then
dismiss it and confirm it left the `proposed` view.

The record is left in `dismissed` state rather than deleted, because the runtime's
agenda is an audit trail: dismissing is the operator's own cleanup action.
"""

import json
import time
import urllib.error
import urllib.request

from phoenix_urls import url

RELAY = url("dev_ui", ("PHOENIX_DEV_UI_PORT",), "PHOENIX_DEV_UI_URL") + "/api"


def call(method: str, path: str, payload=None):
    data = None if payload is None else json.dumps(payload).encode()
    request = urllib.request.Request(
        RELAY + path,
        data=data,
        method=method,
        headers={"Accept": "application/json", "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=45) as response:
            body = response.read().decode("utf-8", "replace")
            return response.status, json.loads(body) if body.strip() else None
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", "replace")
        try:
            return error.code, json.loads(body)
        except json.JSONDecodeError:
            return error.code, body


title = "Relay smoke test candidate"
# A repeat of the same key inside the runtime's dismissal cooldown is suppressed
# (202, `suppressed: true`) by design, so each run uses its own key.
dedup = f"relay-smoke-{int(time.time())}"

status, created = call(
    "POST",
    "/proactive/candidates",
    {
        "title": title,
        "summary": "Created by the integration smoke test to prove the relay can write.",
        "dedup_key": dedup,
        "source": "integration-test",
        "evidence": [{"kind": "smoke", "text": "relay write path"}],
        "confidence": 0.5,
        "urgency": 0.2,
        "impact": 0.1,
        "risk": 0.1,
    },
)
print(f"create  -> {status} {json.dumps(created)[:160] if created else ''}")
if status not in (200, 201):
    raise SystemExit("create failed")

status, agenda = call("GET", "/proactive/candidates?status=proposed&limit=100")
rows = (agenda or {}).get("data", [])
mine = [row for row in rows if row.get("dedup_key") == dedup]
print(f"list    -> {status} {len(rows)} proposed, match={len(mine)}")
if not mine:
    raise SystemExit("the candidate the relay created is not in the agenda")

candidate_id = mine[0]["id"]
print(f"id      -> {candidate_id}  priority={mine[0].get('priority')}")

status, dismissed = call("POST", f"/proactive/candidates/{candidate_id}/dismiss", {})
print(f"dismiss -> {status} {json.dumps(dismissed)[:120] if dismissed else ''}")

status, after = call("GET", "/proactive/candidates?status=proposed&limit=100")
still = [row for row in (after or {}).get("data", []) if row.get("dedup_key") == dedup]
print(f"verify  -> {status} still proposed={len(still)}")
if still:
    raise SystemExit("dismiss did not move the candidate out of the proposed view")

print("\nOK: relay write path works end to end")
