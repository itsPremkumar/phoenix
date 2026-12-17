// bot-detail-route.test.mjs - `/bots/` must never render a blank document.
//
// The defect: a Bots link built from an empty handle navigated to `/bots/`,
// which matches neither `/bots/:name` (a segment is required) nor any other
// route, so React Router rendered nothing - no shell, no message. The fix is
// held at three layers, pinned here: the shared link builder sends an empty
// handle to the roster (workspace-url.test.mjs), the `/bots` route redirects,
// and a catch-all keeps every other unmatched URL on the home shell. The
// detail route also decodes the handle once: React Router already decoded the
// path segment, and a second decode throws on a literal `%`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../../src/App.tsx", import.meta.url), "utf8");

test("the /bots route (empty handle) redirects to the bot roster", () => {
  assert.match(app, /path="\/bots"/, "a route for the bare /bots path must exist");
  assert.match(
    app,
    /<Navigate to=\{workspaceViewUrl\("bots"\)\} replace \/>/,
    "it must land on the roster view, not render nothing",
  );
});

test("every unmatched URL renders the home shell, not an empty document", () => {
  assert.match(app, /path="\*"/, "a catch-all route must exist");
  assert.match(app, /<Navigate to="\/" replace \/>/);
});

test("the bot detail route redirects a blank handle and decodes only once", () => {
  assert.match(app, /const handle = name \?\? ""/, "the param must be read once");
  assert.match(app, /if \(handle\.trim\(\) === ""\)/, "a blank handle must redirect");
  assert.doesNotMatch(
    app,
    /decodeURIComponent/,
    "the router already decoded the segment; decoding again throws on a literal %",
  );
});
