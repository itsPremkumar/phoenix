# Phoenix realtime voice transport

Phoenix exposes the existing `GET /api/multimodal/voice` status contract and accepts a
WebSocket upgrade on that same path. The transport is implemented in
`crates/hosts/phoenix-api/src/routes/multimodal_voice.rs`; configured provider execution reuses
`phoenix-tools::audio::transcribe`.

## Configuration

Realtime limits are part of `[tools.realtime_voice]` in `phoenix.toml`; every field has a
default, so old configuration files remain valid:

```toml
[tools]
stt = true
stt_endpoint = "http://127.0.0.1:8000/v1/audio/transcriptions"
stt_model = "whisper-1"

[tools.realtime_voice]
max_sessions = 16
sample_rate = 16000
frame_ms = 20
max_utterance_bytes = 1920000
energy_threshold = 500
endpoint_silence_ms = 600
min_speech_ms = 250
pre_roll_ms = 150
idle_reset_ms = 3000
max_message_bytes = 4194304
```

The policy validates concurrent session count, allowed sample rate/frame sizes, utterance
size (up to 60 seconds), RMS threshold, endpoint silence, minimum speech and WebSocket message
size at configuration load. The defaults target mono 16 kHz PCM16. Set `server.cors_origins`
for cross-origin browser frontends; otherwise the WebSocket Origin must match the request Host.
Bearer-token clients without an `Origin` header are supported.

## Wire behavior

The server sends a `capabilities` event after upgrade. Clients use JSON text messages:

- `ping` returns a `status` event with `event: pong`.
- `conversation_start` begins bounded PCM energy endpointing. It accepts the advertised
  `sample_rate`, `frame_ms`, mono `channels: 1` and `format: pcm16` settings.
- `audio` carries base64 little-endian PCM16. A voiced interval followed by configured silence
  is wrapped in a WAV header and sent through the configured OpenAI-compatible STT endpoint.
  The server returns `status` and final `transcript` events.
- `conversation_stop` ends and discards any incomplete utterance.
- `transcribe` sends one base64 PCM16 buffer through the same configured STT client.
- `arm` reports `wake_word/not_configured`; Phoenix does not claim wake-word recognition.
- Binary WebSocket messages, malformed JSON, invalid base64, oversized audio and unsupported
  formats produce explicit protocol errors.

The WebSocket requires the `runs:create` permission, uses the normal Phoenix authentication
middleware, applies the configured Origin policy, limits active sessions and bounds frames,
messages and utterance memory. Uploaded PCM and transcripts are not persisted. This stream is
transient; durable multimodal request history remains the responsibility of the existing
HTTP STT/TTS routes and SurrealDB capability ledger.

## Known limitations and verification

The endpointer uses frame RMS energy, not WebRTC VAD or a neural detector. It can be affected
by microphone gain and ambient noise. Wake-word models, interim STT, local Whisper fallback,
provider failover, cancellation during an in-flight provider request, and persisted voice
session history are not implemented. Provider reachability is not probed during capability
reporting. Source tests cover WAV framing, RMS handling and malformed PCM; compilation,
automated tests, database tests and browser-to-backend verification have not yet been run for
this change.

To enable this transport, configure `tools.stt=true`, a reachable `tools.stt_endpoint`, and
authentication/permission policy that grants the operator `runs:create`. For a browser hosted
on another origin, add its exact origin to `server.cors_origins`. Debug the server through its
normal tracing output; audio contents are deliberately not logged.
