# Phoenix live browser stream

Phoenix exposes `POST /api/threads/{thread_id}/browser/navigate` for navigation and
`WS /api/threads/{thread_id}/browser/stream` for the live viewer transport. The socket and
tool route use the same CDP browser session keyed by authenticated owner and thread, so an
agent navigation appears in the viewer and viewer input affects the page used by the tools.
Browser sessions are transient process resources; they are not persisted in SurrealDB. The
registry currently bounds owner/thread browser processes to 32 and active stream sockets to
32. Closing a thread's browser with `browser_close` releases its browser process and profile.

## Authorization and input limits

The endpoint requires `runs:execute`, validates the WebSocket Origin against the configured
CORS origins (or the request Host for same-origin deployments), and requires strict thread
ownership. The browser toolset must be enabled. Seed URLs are limited to absolute HTTP(S)
URLs and pass the browser tool's URL policy, including private-address and metadata-service
checks. A stream accepts JSON text controls up to 64 KiB; coordinates, wheel deltas, key names
and inserted text have independent bounds. Arbitrary CDP commands and JavaScript execution
are not available through this transport.

## Wire protocol

The server sends JSON status and URL messages. It then sends a viewport frame every 250 ms:

```json
{"type":"status","state":"connected","frame_format":"json-base64"}
{"type":"url","url":"https://example.com/","title":"Example"}
{"type":"frame","data":"<base64 JPEG>"}
```

For binary JPEG frames, connect with `?frame_format=binary`; metadata remains JSON and each
frame is one binary WebSocket message. Unknown frame formats are rejected. The default
without the query parameter is JSON/base64 for older clients.

Client controls are JSON objects with `type` equal to `navigate`, `back`, `forward`, `click`,
`move`, `down`, `up`, `wheel`, `key`, or `text`. Mouse events require numeric `x` and `y`;
wheel also requires `dx` and `dy`; click/down/up may specify `button` (`left`, `middle`, or
`right`); key uses Phoenix's existing safe key allowlist; text is inserted with the DevTools
input API and is limited to 8 KiB. Errors are sent as `input_error` or `error` JSON events.
Binary client controls are unsupported.

## Integration status

Backend routes and the shared session mechanism are now implemented in
`crates/hosts/phoenix-api/src/routes/browser_stream.rs`, `crates/plugins/tools/phoenix-tools/src/lib.rs`, and
`crates/plugins/tools/phoenix-tools/src/browser.rs`. The current Phoenix frontend has no live-frame WebSocket
consumer, so a browser UI cannot yet render this protocol. Backend compilation, automated
tests, database tests, and browser-to-frontend runtime verification have not been run under
the current code-first instruction. The transport keeps browser handles in memory; SurrealDB
stores no non-recoverable CDP socket or Chrome child-process state.
