"""Render every workspace view through the running Next.js UI.

For each view id in `frontend/src/lib/workspace-view.ts` this fetches
`/?view=<id>` from the UI server and records the status, the response size and
whether the page still shows the loading skeleton (which means the section never
resolved on the server).
"""

import json
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

from phoenix_urls import url

UI = url("dev_ui", ("PHOENIX_DEV_UI_PORT",), "PHOENIX_DEV_UI_URL")
SOURCE = Path("frontend/src/lib/workspace-view.ts")

text = SOURCE.read_text(encoding="utf-8")
block = text[text.index("export const WORKSPACE_VIEW_IDS") : text.index("] as const")]
views = re.findall(r'^\s*"([a-z][a-z-]*)",?\s*$', block, re.M)

rows = []
for view in views:
    url = f"{UI}/?view={view}"
    try:
        with urllib.request.urlopen(url, timeout=90) as response:
            body = response.read().decode("utf-8", "replace")
            status = response.status
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", "replace")
        status = error.code
    except Exception as error:  # noqa: BLE001 - reported, not swallowed
        rows.append({"view": view, "status": 0, "bytes": 0, "note": str(error)})
        continue

    note = []
    if status != 200:
        note.append("non-200")
    if 'data-view-fallback' in body or "Loading workspace" in body:
        note.append("skeleton")
    if "Application error" in body or "Internal Server Error" in body:
        note.append("app-error")
    rows.append(
        {"view": view, "status": status, "bytes": len(body), "note": ",".join(note)}
    )

problems = [row for row in rows if row["status"] != 200 or row["note"]]
print(f"views checked: {len(rows)}   problems: {len(problems)}\n")
for row in rows:
    flag = "FAIL" if row["status"] != 200 or row["note"] else "ok  "
    print(f"{flag} {row['view']:<16} {row['status']:>3} {row['bytes']:>7} bytes  {row['note']}")

if problems:
    print("\n" + json.dumps(problems, indent=2))
    sys.exit(1)
