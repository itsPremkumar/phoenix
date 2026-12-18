# Misc Surfaces Subsystem Plan - Phoenix Rust Frontend (egui)

> Subsystem 12 of the Task 12 rollout. Parent plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`. The old frontend is read-only reference.

**Goal:** Port the miscellaneous surfaces - the lion companion (model, placement, motion, illustration, settings menu), voice controls plus the voice session protocol, the browser session gate, the debug panel and the shared a11y/debug-log libraries - to egui in `rust-frontend/`, preserving every honesty rule of the React app and soft-coding every value.

**Architecture:** `ui-api` owns the wire models and calls for session identity, voice capabilities/tickets and server preferences over the foundation `ApiClient`. `ui-core` owns pure logic: companion state/action/skin models, settings normalization, keep-out placement, motion easing and timing, voice reducer and PCM framing, capability/transcript/status precedence, the session-gate decision table, overlay ownership/focus-trap model and the bounded redacting debug log. `ui-sections` renders the companion overlay, voice toolbar, sign-in gate and debug overlay from `ui_design` primitives inside `ScreenContext`. Device audio capture is a platform port owned by `ui-app`; this subsystem owns the port trait and the pure pipeline, and a real-device smoke check is a manual gate that is recorded blocked when no device exists.

**Tech Stack:** egui 0.38, eframe 0.38, egui_extras 0.38, egui_kittest 0.38 (Harness, snapshots), Rust 1.99.1 (edition 2024), serde + serde_json + toml from the foundation workspace. No new runtime dependencies: voice transport reuses the gateway WebSocket and the foundation HTTP client; no audio crate is added by this plan.

**Spec:**
- Old reference (read-only): `frontend/src/components/lion-pet/` (LionPet.tsx, lion-pet-model.ts, lion-pet-config.ts, useLionPetActivity.ts, lion-pet.css, index.ts), `frontend/src/components/LionPet.tsx`, `VoiceControls.tsx`, `BrowserSessionGate.tsx`, `DebugPanel.tsx`, `frontend/src/lib/voice.ts`, `frontend/src/lib/a11y.ts`, `frontend/src/lib/debug-log.ts`.
- Supporting read-only references: `frontend/src/lib/auth-session.ts`, `frontend/src/lib/preferences.ts`, `frontend/src/lib/speech.ts`, `frontend/src/lib/multimodal.ts`, `frontend/src/components/chat/composer/ComposerVoice.tsx`, `frontend/src/main.tsx`.
- Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` - Global Constraints, File Structure, Soft-Coding Policy, Tasks 1-8 and Task 12 row 12.

**Global Constraints**
- Soft coding only: every color, size, string, route, endpoint, timeout, limit and feature list resolves from `rust-frontend/config/*.toml`; structural literals (enum/type names, TOML keys, protocol event names, control sentinels) are named constants documented where non-obvious.
- Rust 1.99.1, edition 2024; the `rust-frontend` workspace lints apply (`unsafe_code = "forbid"`; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented` denied).
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors; tests return `Result` and use `?`.
- `frontend/` stays untouched; the readonly guard must stay clean.
- No commits are made by this subsystem; commit steps run only when the operator authorizes them. Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

**Review Focus (5 risks)**
1. **Companion covering controls** - the pet is decorative but its hit area is not; it must never park on the composer, sidebar footer or an open dialog. Keep-out geometry is pure and tested; when no slot is clear the pet renders nothing rather than a corner.
2. **Voice honesty** - terminal states absorb events, `wake_armed` is never claimed before audio frames reach the wire, and mic/speaker/setup absence is disclosed with the server's own reason, never faked as ready.
3. **False sign-out** - a network failure during revalidation must never clear the session; only the backend's `/auth/me` verdict (401 plus setup status) decides the sign-in transition.
4. **Debug-log leakage** - redaction is by construction (sensitive keys, bearer/basic, token shapes, URL scrub, truncation), errors contribute name + message only, and the buffer is bounded.
5. **Reduced motion and focus ownership** - every animation has a reduced-motion path, and only the topmost overlay answers Tab/Escape and restores focus.

## Old-Reference Inventory

`frontend/src/components/lion-pet/LionPet.tsx` - companion shell: SVG illustration, state/action labels, bubble, nameplate, drag/keyboard menu, skins, actions, scale bounds, auto actions, hidden/show buttons, keep-out nudging, desktop-overlay bridge calls.
`frontend/src/components/lion-pet/lion-pet-model.ts` - storage key, states/actions/skins, settings defaults/normalization, position clamps, overlap and keep-out placement, skin lookup, state/action messages, interaction lines, message sanitizing.
`frontend/src/components/lion-pet/lion-pet-config.ts` - master feature switch (`LION_PET_ENABLED`, currently false; feature kept intact).
`frontend/src/components/lion-pet/useLionPetActivity.ts` - approval/loading to pet-state derivation and the reset timer.
`frontend/src/components/lion-pet/lion-pet.css` - pet geometry, bubble/menu sizing, animation table (breathe, state, action, leg/head/tail), reduced-motion override.
`frontend/src/components/lion-pet/index.ts` - barrel of the exported model surface.
`frontend/src/components/LionPet.tsx` - compatibility re-export of the feature folder.
`frontend/src/components/VoiceControls.tsx` - mic/arm/conversation/autoplay/reset buttons, disabled rules, titles, status line and interim transcript.
`frontend/src/components/BrowserSessionGate.tsx` - session context, `/auth/me` revalidation, expired notice, sign-in/setup form, sign-out and history-owner handoff.
`frontend/src/components/DebugPanel.tsx` - dismissible read-only debug log overlay (newest first, clear, hide, level colors).
`frontend/src/lib/voice.ts` - capabilities parsing, autoplay preference, speech playback hooks, reducer, PCM/base64 framing, `VoiceSession` WebSocket state machine, event parsing, utterance dedupe, outbox bounds.
`frontend/src/lib/a11y.ts` - overlay ownership stack, focus-trap rules, autofocus priority, scroll-lock refcount, activation keys.
`frontend/src/lib/debug-log.ts` - bounded ring buffer, redaction/truncation, subscriber fan-out, global error capture.
`frontend/src/lib/auth-session.ts` - BrowserSession shape, `/auth/me` + setup-status flow, sign-in cookie verification, sign-out confirmation.
`frontend/src/lib/preferences.ts` - server-backed preference reads/writes used by companion and autoplay settings.

## Typed API Models (`ui-api`)

- `BrowserSession` - `id: String`, `kind: String`, `email: Option<String>`, `display_name: Option<String>`, `roles: Vec<String>`.
- `BrowserSessionState` - `Authenticated { session: BrowserSession }` | `SignIn { needs_setup: bool }`; `SetupStatus` - `needs_setup: bool`.
- `VoiceCapabilities` - `enabled: bool`, `stt: bool`, `tts: bool`, `wake_word: bool`, `detail: Option<serde_json::Value>`.
- `CapabilitiesReport`, `VoiceBlock`, `CapabilityRow`, `WakeWordInfo`, `StreamingInfo` - consumes `ui-api::models::settings` from the Settings plan, the single owner; this plan defines no second copy.
- `VoiceSessionTicket` - `websocket_url: String`.
- `VoiceServerEvent` - tagged enum: `Capabilities { report }`, `Status { state: Option<String>, event: Option<String>, sample_rate: Option<u32>, frame_ms: Option<u32> }`, `ConversationStarted`, `ConversationStopped`, `Score { score: f64, threshold: f64 }`, `Wake { score: f64, threshold: f64, engine: Option<String> }`, `Transcript { kind: VoiceTranscriptKind, text: String, engine: Option<String>, tier: Option<String>, utterance_id: Option<u64> }`, `WakeTranscript { text, engine, tier }`, `WakeError { detail: String }`, `Engine { capability: String, status: String, detail: String }`, `Error { message: String }`, `Unknown { event_type: String }`.
- `VoiceTranscriptKind` - `Partial` | `Final` (the voice-only kind; the run inspector owns `RunTranscriptKind` and neither is re-exported at a crate root).
- `LionPetPreferences` - `values: BTreeMap<String, String>` (namespace `ui.lionpet`); `AutoplayPreference` - `enabled: bool`.
- `PreferenceEnvelope<T>` - consumes `ui-api::models::settings` from the Settings plan, the single owner; no second definition here.
- `SessionError` / `VoiceApiError` - typed variants (`NotConfirmed`, `CookieNotAccepted`, `SignOutUnconfirmed`, `InvalidTicket { reason }`, `Transport`, `Status { code }`, `Decode`) with field context.

## Module Layout

```
crates/ui-core/src/misc/
  mod.rs             MiscState, CompanionLayer, GateState, re-exports
  companion.rs       state/action/skin models, settings normalize, messages, activity timer
  companion/placement.rs  PetRect, KeepOut, overlaps, resolve_placement, resolve_safe_right
  companion/motion.rs     ease_in_out, motion rules, travel clamp, action durations, auto pick
  companion/illustration.rs  deterministic face/pose parameters from state+action+skin
  voice/mod.rs       VoiceState, VoicePhase, VoiceEvent, reduce, phase_of, terminal
  voice/frames.rs    float_to_pcm16, downsample, pcm16_to_base64, limits
  voice/capabilities.rs  parse report, realtime/tts availability, engine summary
  voice/status.rs    status key + args precedence, button enablement
  session.rs         BrowserSession models, gate transitions, history owner, sign-out verify
  a11y.rs            OverlayOwnership, autofocus priority, activation keys, focus restore
  debug_log.rs       bounded ring buffer, redaction, truncation, subscribers, install

crates/ui-sections/src/misc/
  mod.rs             register_overlays() and the gate wrapper used by the shell
  companion.rs       floating companion Area, illustration painter, bubble, menu, reveal button
  companion_menu.rs  skins/actions/toggles/scale/position controls
  voice_controls.rs  voice toolbar and status line
  session_gate.rs    connect / sign-in / setup screen
  debug_panel.rs     gated debug overlay
```

## TDD Tasks

### 1. Companion model, defaults and settings normalization
**Files:** create `rust-frontend/tests/fixtures/misc/lion_pet_settings.json`; `crates/ui-core/src/misc/companion.rs`, `crates/ui-core/tests/misc_companion.rs`.
**Interfaces:** `CompanionState` (7 variants), `CompanionAction` (13), `CompanionSkinId` (6), `CompanionPosition`, `CompanionSettings`; `normalize_settings`, `clamp_scale`, `clamp_position`, `skin_from`, `sanitize_message`, `state_label_key`, `action_label_key`, `state_message_key`, `action_message_key`, `interaction_key`, `derive_activity`, `tick_activity`.
**Tests:**
- `shipped_defaults_match_the_config` - `visible == true`, `scale == 1.0`, `sound == false`, `autonomous_actions == true`, `skin == Golden`, `position == CompanionPosition { right: 1.5, bottom: 9.0 }`.
- `scale_is_clamped_and_rounded` - `clamp_scale(NAN) == 1.0`, `clamp_scale(1.5) == 1.35`, `clamp_scale(0.4) == 0.7`, `clamp_scale(1.234) == 1.23`.
- `position_is_clamped_to_the_configured_range` - `clamp_position(-5.0, 1.5) == 0.0`, `clamp_position(120.0, 9.0) == 96.0`, `clamp_position(NAN, 9.0) == 9.0`.
- `unknown_skin_falls_back_to_the_configured_default` - `skin_from("dragon") == Golden`; `skin_from("frost") == Frost`.
- `normalize_keeps_false_booleans`: `{"visible":false,"sound":false,"skin":"frost"}` -> `visible == false`, `sound == false`, `skin == Frost`, `autonomous_actions == true`.
- `message_sanitizing_strips_controls_and_caps_length` - `"  hi\u{0} there  "` -> `"hi there"`; 200 `'a'` -> 160 chars; `"\u{1}\u{2}"` -> fallback.
- `every_companion_key_exists_in_copy` - all state/action/interaction keys resolve through `CopyCatalog::get`; `interaction_key(0) == "companion.interaction.0"`.
- `approval_wins_only_when_not_loading` - `derive_activity(true, true) == Idle`, `(false, true) == Waiting`, `(false, false) == Idle`; `tick_activity` at 4999 ms stays `Waiting`, at 5000 ms returns `Idle`.

### 2. Keep-out placement geometry
**Files:** create `rust-frontend/tests/fixtures/misc/keepout_layout.json` (viewport 1400x900, pet 190x210, composer {268,900,640,820}, sidebar footer {0,255,700,860}); `crates/ui-core/src/misc/companion/placement.rs`, `crates/ui-core/tests/misc_placement.rs`.
**Interfaces:** `PetRect`, `KeepOut`, `Placement`; `overlaps(a, b, gap)`, `overlaps_any`, `resolve_placement(args) -> Option<Placement>`, `resolve_safe_right(args) -> f64`.
**Tests:**
- `clear_position_is_returned_unchanged` - desired `right 1200, bottom 110` -> `Some(Placement { right: 1200.0, bottom: 110.0 })`.
- `horizontal_sweep_is_nearest_first` - desired `right 400, bottom 100` -> `Some(Placement { right: 298.0, bottom: 100.0 })` (left side is nearer than the 1144 alternative).
- `vertical_fallback_lands_above_a_drawer` - viewport 400x600, drawer {0,400,300,600}, desired `right 100, bottom 50` -> `Some(Placement { right: 100.0, bottom: 312.0 })`.
- `no_clear_slot_is_none_not_a_corner` - viewport 400x400, drawer {0,400,200,400}, desired `right 100, bottom 0` -> `None`.
- `overlaps_respects_the_configured_gap` - gap 12: adjacent rect at left 111 -> true, left 112 -> false; gap 0: left 100 -> false.
- `safe_right_clears_the_composer_at_a_fixed_height` - desired 400, bottom 100 -> `298.0`; empty keep-outs -> `400.0`.

### 3. Motion easing, travel and timing
**Files:** create `rust-frontend/tests/fixtures/misc/lion_pet_actions.json`; `crates/ui-core/src/misc/companion/motion.rs`, `crates/ui-core/tests/misc_motion.rs`.
**Interfaces:** `ease_in_out(progress) -> f64`, `MotionRule { distance, duration_ms }`, `motion_rule(action, &CompanionConfig) -> Option<MotionRule>`, `travel(rule, available, reduced_motion) -> Option<f64>`, `action_duration(&CompanionConfig, action) -> u64`, `auto_action_pick(seed, &[CompanionAction]) -> Option<CompanionAction>`.
**Tests:**
- `easing_matches_the_quadratic_curve` - `0.0 -> 0.0`, `0.25 -> 0.125`, `0.5 -> 0.5`, `0.75 -> 0.875`, `1.0 -> 1.0`.
- `only_motion_actions_have_rules` - `motion_rule(Walk)` is `Some`, `motion_rule(Idle)` is `None`, `motion_rule(Roar)` is `None`.
- `travel_is_clamped_to_available_space` - walk distance 150, available 40 -> `Some(40.0)`; available 7.9 -> `None`.
- `reduced_motion_disables_travel` - `travel(walk, 150, true) == None` (the pure contract: no motion offset).
- `action_durations_come_from_config` - `action_duration(Sleep) == 6500`, `action_duration(Idle) == 0`.
- `auto_actions_exclude_idle_and_sleep` - configured list contains neither; `auto_action_pick(0) == Some(Walk)`, `auto_action_pick(11) == Some(Spin)` for the 11-entry shipped list.

### 4. Debug log ring buffer and redaction
**Files:** create `rust-frontend/tests/fixtures/misc/debug_redaction_cases.json`; `crates/ui-core/src/misc/debug_log.rs`, `crates/ui-core/tests/misc_debug_log.rs`.
**Interfaces:** `DebugLevel`, `DebugEntry { level, message, timestamp_ms, data: Option<String> }`, `DebugLog`; `DebugValue` (`Text`, `Integer`, `Float`, `Bool`, `Null`, `Error { name, message }`, `Url(String)`, `Array(Vec<DebugValue>)`, `Map(BTreeMap<String, DebugValue>)`); `create_debug_log(capacity)`, `redact_text(&str) -> String`, `stringify_for_debug(&DebugValue) -> String`, `install_debug_log(target)`. JSON values are acyclic by construction, so no cycle marker is ported.
**Tests:**
- `capacity_drops_the_oldest_entry` - capacity 3, record `m1..m4` -> `recent()` is `["m4","m3","m2"]`.
- `recent_respects_a_limit` - limit 2 -> `["m4","m3"]`; limit 0 -> empty.
- `sensitive_object_keys_are_replaced` - `{"password":"hunter2","nested":{"apiKey":"k"}}` -> data string contains `"password":"[redacted]"` and `"apiKey":"[redacted]"`.
- `urls_lose_credentials_query_and_fragment` - `redact_text("https://user:pass@example.test/path?q=1#frag") == "https://example.test/path"`.
- `token_shapes_are_redacted` - `"sk-abcdefgh12345678"` -> `"[redacted]"`; `"ghp_abcdefgh12345678"` -> `"[redacted]"`.
- `key_value_secrets_are_redacted` - `"token=abc123"` -> `"token=[redacted]"`.
- `errors_keep_only_name_and_message` - `DebugValue::Error { name: "TypeError", message: "x failed" }` -> `"TypeError: x failed"` exactly.
- `long_strings_are_truncated_with_a_marker` - 600 chars -> length `512 + "…[truncated]".len()` and ends with the marker.
- `depth_and_item_limits_apply` - depth-6 nesting contains `"[truncated]"`; 60-item array -> 50 items.
- `subscribe_unsubscribe_and_clear` - two entries reach the listener; after unsubscribe none; `clear()` -> `recent().is_empty()`.

### 5. Overlay ownership, focus trap and activation keys
**Files:** `crates/ui-core/src/misc/a11y.rs`, `crates/ui-core/tests/misc_a11y.rs`.
**Interfaces:** `OverlayOwnership { enter, leave, is_top, depth }`, `create_overlay_ownership()`, `pick_autofocus(marked, stops, panel)`, `activates_on(key, passive_arrow) -> bool`, `FocusTrap { owner, restore_to }`.
**Tests:**
- `topmost_overlay_owns_the_keyboard` - enter a, enter b -> depth 2, `is_top(b)` true; leave b -> `is_top(a)` true; leave an unknown token -> depth 1.
- `double_leave_cannot_pop_another_overlay` - leave b twice -> depth 1, top is a.
- `autofocus_prefers_marker_then_field_then_panel` - marked Some -> marked; stops `[Button, Input]` -> `Input`; stops `[Button]` -> panel.
- `activation_keys_match_role_button` - Enter true, Space true, ArrowDown true, ArrowDown with `passive_arrow` false, `"a"` false.
- `focus_restore_belongs_to_the_top_overlay` - a enters (opener oa), b enters (opener ob), a leaves -> restore target remains `ob`, not `oa`.

### 6. Voice reducer and terminal states
**Files:** `crates/ui-core/src/misc/voice/mod.rs`, `crates/ui-core/tests/misc_voice_state.rs`.
**Interfaces:** `VoiceState` (8), `VoicePhase` (5), `VoiceMode` (4), `VoiceEvent` (18), `reduce(state, event) -> VoiceState`, `is_terminal`, `phase_of(state, mode, paused) -> VoicePhase`.
**Tests:**
- `terminal_states_absorb_every_event` - `reduce(WsClosed, ArmOk) == WsClosed`; `reduce(AuthFailed, ConversationStop) == AuthFailed`; `reduce(WsClosed, Reset) == Idle`.
- `arm_ok_only_from_idle` - idle -> WakeArmed; WakeArmed + ArmOk -> WakeArmed; Listening + ArmOk -> Listening.
- `disarm_only_from_armed_or_listening` - WakeArmed -> Idle; Listening -> Idle; Processing -> Processing.
- `listen_edges_are_guarded` - Idle + ListenStart -> Listening; Listening + ListenStop -> Processing; Processing + ListenStart -> Processing.
- `conversation_pause_resume_stop` - Listening + Pause -> Processing; Processing + Resume -> Listening; Speaking + Resume -> Speaking; Speaking + Stop -> Idle.
- `play_never_hijacks_a_voice_session` - Idle + Play -> Speaking; WakeArmed + Play -> WakeArmed; Speaking + PlayEnd -> Idle.
- `phase_follows_state_and_conversation` - Speaking -> `Speaking`; Processing -> `Thinking`; Listening -> `Listening`; conversation paused -> `Thinking`; conversation idle -> `Waiting`; otherwise `Idle`.

### 7. Voice audio framing
**Files:** `crates/ui-core/src/misc/voice/frames.rs`, `crates/ui-core/tests/misc_voice_frames.rs`.
**Interfaces:** `float_to_pcm16(&[f32]) -> Vec<i16>`, `downsample(&[f32], source_rate, target_rate) -> Result<Vec<f32>, FrameError>`, `pcm16_to_base64(&[i16]) -> Result<String, FrameError>`.
**Tests:**
- `pcm16_clamps_and_silences_non_finite` - `[0.0, 1.0, -1.0, 2.0, -2.0, NAN]` -> `[0, 32767, -32768, 32767, -32768, 0]`.
- `identity_downsample_returns_the_input` - 16000 -> 16000 keeps `[1.0, 2.0]`.
- `box_downsample_averages_three_samples` - 48000 -> 16000 on `[1..8]` -> `[2.0, 5.0]` (two full boxes; the trailing two samples are dropped).
- `invalid_rates_are_typed_errors` - source 0 -> `Err(FrameError::InvalidRate { rate: 0 })`; target NaN -> `Err`.
- `base64_matches_the_wire_encoding` - `pcm16_to_base64(&[0, 1, -1]) == "AAABAP//"`.
- `empty_input_is_empty_output` - empty slice -> empty Vec for all three functions.

### 8. Voice capabilities, transcript classification and status precedence
**Files:** create `rust-frontend/tests/fixtures/api/voice_capabilities.json` (voice.enabled true; rows stt available, tts degraded, wake_word available, vision available); `crates/ui-core/src/misc/voice/capabilities.rs`, `crates/ui-core/src/misc/voice/status.rs`, `crates/ui-core/tests/misc_voice_status.rs`.
**Interfaces:** `parse_capabilities(&serde_json::Value) -> VoiceCapabilities`, `classify_transcript_event(&Map) -> Option<VoiceTranscriptKind>`, `voice_status_key(&VoiceView, &VoiceCapabilities) -> StatusLine { key, args }`, `mic_enabled`, `arm_enabled`, `realtime_enabled`, `autoplay_enabled`.
**Tests:**
- `capabilities_require_enabled_and_an_available_row` - fixture -> `enabled true, stt true, tts false, wake_word true`.
- `unreachable_capabilities_are_all_false` - transport failure -> all four false.
- `real_time_requires_voice_and_stt` - `(false, true)` -> unavailable; `(true, false)` -> unavailable; `(true, true)` -> available even when tts is false.
- `transcript_event_classification` - `transcript_partial` -> Partial; `interim` -> Partial; `transcript` -> Final; `transcript` + `final=false` -> Partial; `transcript` + `is_final="false"` -> Partial; `transcript` + `partial=1` -> Partial; `score` -> None.
- `status_precedence_terminal_first` - WsClosed with reason `"boom"` plus arming -> key `voice.status.ws_closed`, arg `"boom"`.
- `status_precedence_conversation` - active muted, not speaking -> `voice.status.muted`; speaking -> `voice.status.speaking`; thinking -> `voice.status.thinking`; listening -> `voice.status.listening_hands_free`; else -> `voice.status.waiting_for_speech`.
- `status_precedence_dormant` - arming -> `voice.status.arming`; processing -> `voice.status.transcribing`; speaking -> `voice.status.speaking`; listening -> `voice.status.listening`; armed with engine `golden`, threshold 0.5, score 0.42 -> `voice.status.wake_armed` args `["golden", "0.5", "0.42"]`; error `"boom"` -> `voice.status.error`; no report -> `voice.status.checking_engines`; disabled -> `voice.status.voice_disabled`.
- `engine_summary_lists_at_most_three` - four available rows -> arg `"stt whisper · tts piper · wake golden"`.
- `button_enablement_table` - terminal -> all four disabled; no report -> mic/arm/realtime disabled; processing outside conversation -> mic disabled; conversation responding -> mic disabled; wake unavailable -> arm disabled; tts unavailable -> autoplay disabled while mic stays enabled.

### 9. Browser session gate
**Files:** create `rust-frontend/tests/fixtures/api/browser_session.json` (`{"authenticated":true,"id":"user_owner","kind":"session","roles":["owner"],"email":"owner@example.test","display_name":"Owner"}`) and `browser_sign_in.json` (`{"needs_setup":true}`); `crates/ui-api/src/models/session.rs`, `crates/ui-api/src/client/session.rs`, `crates/ui-core/src/misc/session.rs`, `crates/ui-api/tests/misc_session_api.rs`, `crates/ui-core/tests/misc_session.rs`.
**Interfaces:** `BrowserSession`, `BrowserSessionState`, `SessionError`, `parse_session(&Value) -> Result<BrowserSession, SessionError>`, `gate_transition(&GateState, FetchOutcome) -> GateTransition`, `history_owner(&BrowserSession) -> Option<String>`, `verify_sign_out(me_status) -> Result<SignedOut, SessionError>`.
**Tests:**
- `session_identity_is_measured_not_inferred` - fixture -> id `"user_owner"`, kind `"session"`, roles `["owner"]`, email `Some("owner@example.test")`, display_name `Some("Owner")`.
- `unauthenticated_body_is_refused` - `{"authenticated":false}` -> `Err(SessionError::NotConfirmed)`.
- `malformed_identity_fields_are_refused` - id `"bad id!"` -> Err; roles `["owner", 3]` -> Err.
- `unauthorized_then_setup_status_shows_sign_in` - me 401 + fixture -> `SignIn { needs_setup: true }`.
- `network_failure_does_not_sign_the_user_out` - Authenticated + Transport `"connection refused"` -> state unchanged, notice `Some("connection refused")`.
- `service_account_keeps_no_local_archive_owner` - kind `service` -> `None`; kind `session` id `user_owner` -> `Some("user_owner")`.
- `sign_in_verifies_the_cookie_session` - needs_setup true calls initialize then login; me returns kind `api_token` -> `Err(SessionError::CookieNotAccepted)` with no session emitted.
- `sign_out_is_confirmed_by_a_401` - me 401 -> Ok; me 200 -> `Err(SessionError::SignOutUnconfirmed)`.

### 10. Companion view
**Files:** `crates/ui-sections/src/misc/companion.rs`, `companion_menu.rs`, `crates/ui-sections/tests/misc_companion.rs`.
**Interfaces:** `companion_pet(ctx: &mut ScreenContext<'_>)`, `KeepOutRegistry { register(rect), rects() }`, `CompanionViewState { settings, action, bubble, menu_open, blocked }`.
**Tests (kittest, `AppHarness::from_config`):**
- `pet_renders_bubble_and_nameplate_for_the_state` - Working -> bubble equals `copy.get("companion.state.working")` and nameplate shows "Working".
- `pet_never_parks_on_a_registered_keepout` - register composer {268,900,640,820}, saved `right 600, bottom 100`, shipped pet token size 190x210 -> painted `right == 298.0` (nearest clear sweep); with a full-viewport keep-out no companion node exists.
- `menu_toggles_settings_and_actions` - secondary click -> menu node "Lion companion settings"; skin "Frostmane" -> `settings.skin == Frost`; "Automatic actions" -> boolean flips.
- `reduced_motion_paints_zero_travel_and_still_changes_action` - reduced motion on -> the view renders travel `0.0` after two frames (it maps the pure `None` to a zero offset) while the action still changes.
- `hide_button_removes_the_pet_and_shows_the_reveal_button` - click "Hide the Phoenix lion companion" -> pet gone, "Show lion" present; click -> pet back.
- `scale_controls_respect_the_configured_bounds` - at 0.7 the smaller button does not change the value; at 0.8 it becomes 0.7.

### 11. Voice controls view
**Files:** `crates/ui-sections/src/misc/voice_controls.rs`, `crates/ui-sections/tests/misc_voice_controls.rs`.
**Interfaces:** `voice_controls(ctx: &mut ScreenContext<'_>)`, `VoiceControlsState { view, capabilities, interim, autoplay, published }`, `VoiceControlsAction` (`ToggleMic`, `ToggleArm`, `ToggleConversation`, `ToggleAutoplay`, `Reset`, `PauseConversation`, `SendTranscript`).
**Tests:**
- `control_group_exposes_named_buttons` - group "Voice and wake word controls" has four buttons whose labels equal the resolved mic/arm/realtime/autoplay title keys.
- `terminal_state_shows_reset_and_disables_controls` - WsClosed -> reset present; mic, arm, realtime disabled.
- `status_line_is_polite_and_capped` - status node text equals the resolved `voice.status.*` line; measured width `<=` token `voice.status_max_width`.
- `interim_transcript_is_displayed`: partial `"hello"` -> node "Interim voice transcript" with `“hello”`.
- `conversation_final_pauses_before_send` - final transcript -> action order `[PauseConversation, SendTranscript]`; resume only after the token increments.
- `autoplay_toggle_requires_tts` - tts unavailable -> autoplay disabled and title equals `voice.autoplay_tts_unavailable`.

### 12. Session gate and debug panel views
**Files:** `crates/ui-sections/src/misc/session_gate.rs`, `debug_panel.rs`, `crates/ui-sections/tests/misc_session_gate.rs`, `crates/ui-sections/tests/misc_debug_panel.rs`.
**Interfaces:** `session_gate(ctx: &mut ScreenContext<'_>, content: SectionRenderer) -> GateOutcome`, `debug_panel(ctx: &mut ScreenContext<'_>)`.
**Tests:**
- `gate_blocks_children_until_authenticated` - unauth -> no child section node; authenticated -> child node present.
- `setup_state_changes_the_title_and_button` - needs_setup -> "Create owner account" + "Create account and sign in"; otherwise "Sign in to Phoenix" + "Sign in".
- `expired_notice_is_honest_about_data` - expired -> text contains "your saved data was not deleted"; no notice otherwise.
- `sign_in_rejects_an_empty_form` - email `""` -> `session.email_required`; API call count 0.
- `debug_panel_is_gated_by_config_and_chord` - flag false and no chord -> no panel; chord -> panel; flag true -> panel by default.
- `debug_panel_renders_newest_first_and_clears` - `m1,m2,m3` -> order `m3,m2,m1`; clear -> "No debug entries yet.".

### 13. Snapshots, diagnose and subsystem acceptance
**Files:** `crates/ui-verify/tests/misc_snapshots.rs`; `rust-frontend/tests/scripts/misc_companion.json`, `misc_voice.json`, `misc_session.json`, `misc_debug.json`.
**Interfaces:** `AppHarness::from_config(config_path)`, `SnapshotStore::new(&VerificationConfig)`, `phoenix-ui-verify --config rust-frontend/config/ui.toml --script <json> --diagnose`.
**Tests:** the snapshot matrix below, plus `diagnose_is_clean_for_every_misc_script` - each of the four scripts yields zero `Diagnostic`s for the configured codes.

## Snapshot Matrix

- Axes: theme `phoenix-dark` | `phoenix-light` x scale `1.0` | `1.5` | `2.0` x viewport `1400x900` | `960x600` = 12 combinations.
- Screens: `companion_idle`, `companion_menu`, `voice_controls`, `session_gate_sign_in`, `debug_panel` - each runs all 12 combinations: 60 golden PNGs named by `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`, i.e. `misc/{theme}_{scale}_{viewport}_{screen}.png` under the configured snapshot directory.
- Extra interaction states at `phoenix-dark`, scale `1.0`, `1400x900` only: `companion_blocked`, `voice_terminal_error`, `session_expired`, `debug_redacted` - 4 more (64 total).
- Comparison uses `snapshot_threshold = 0.6` and `snapshot_max_failed_pixels = 0` from `VerificationConfig`; failures write `.new.png` and `.diff.png`. Reduced-motion snapshots reuse the same screens with motion tokens zeroed.

## Acceptance Criteria

- `cargo test --workspace` in `rust-frontend/` (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) green; every task's test count asserted, no filter matching zero tests.
- `cargo clippy --workspace --all-targets -j 1 -- -D warnings` and `cargo fmt --all --check` exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` clean on all four misc scripts (zero overlap/clipped_text/zero_size/duplicate_id/unnamed_control/contrast/off_screen findings).
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings under `ui-sections/src/misc` or `ui-app`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No `unsafe`, `allow`/`expect`, `unwrap`/`expect`, `panic!`/`todo!` in new code (grep count 0).
- All 64 snapshots reviewed and stored under `rust-frontend/tests/snapshots/misc/`.
- No commits unless the operator authorizes them.

## Soft-Coding Table

| Value | Source |
|---|---|
| Companion defaults, scale/position bounds, keep-out gap, pet/bubble/menu sizes, motion distances and durations, action durations, auto-action list, idle delay range, message cap, heart duration, skin palettes | `config/ui.toml` `[companion]` |
| Voice protocol caps (socket buffer, outbox, sample rates, frame ms set, batch ms, connect timeout, PTT cap, speech cap, engine list size, ticket hex length) | `[voice]` |
| Debug capacity, message/leaf lengths, depth, item caps, redaction patterns | `[debug_log]` |
| Session revalidate/sign-in timeouts | `[session]` |
| API routes (`/api/v1/auth/*`, `/api/multimodal/*`, preferences, voice socket path) | `[misc.routes]` |
| Every label, sentence, status word and title | `CopyCatalog` keys `companion.*`, `voice.*`, `session.*`, `debug.*` |
| Colors, spacing, radius, type scale, motion, status-line width | `TokenSet` (`config/themes/*.toml`) |
| API host/port, request timeouts, retries | `ApiSettings` |
| Snapshot threshold, diagnostic codes, fixture/script/snapshot dirs | `VerificationConfig` |

## Foundation Integration Points

- `UiConfig` - extend with `[companion]`, `[voice]`, `[session]`, `[debug_log]` and `[misc.routes]`; validate positive caps, unique auto-action ids and non-empty routes in the foundation `validate` style; never redefine `UiConfig`.
- `TokenSet` - pet chrome, status-line width, colors, spacing and motion come from `ui_design::tokens::TokenSet`; no `Color32` literal in misc views.
- `CopyCatalog` - every string through `CopyCatalog::get("companion.…")?` (or `voice.`/`session.`/`debug.`); a missing key is a typed error rendered by the shell, never a silent default.
- `ScreenContext` - every misc view takes `&mut ScreenContext<'_>`; keep-out rects travel through `KeepOutRegistry` in app state, not a redefinition of `ScreenContext`.
- `AppHarness` - `ui_verify::harness::AppHarness::from_config` drives every kittest flow and the snapshot matrix; raw `egui_kittest::Harness` keeps its own name; `SnapshotStore` owns golden comparison.
- `ApiClient` - session, voice and preference calls go through the foundation client; no second HTTP stack and no hardcoded base URL.
- `SectionRegistry` - `session_gate` wraps section rendering; the companion and debug panel are overlay layers drawn after the shell, not navigation entries.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; the misc surfaces are overlays/gate wrappers and add no navigation id of their own.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
