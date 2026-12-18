# Network and channels subsystem plan

**Subsystem:** Network & channels - three routed workspaces: Phoenix Network (`peers`), External Phoenix (`external-alpha`) with its embedded Phoenix Link panel, and Channels (`channels`); plus the shared connectivity read model consumed by the Vitals and workspace-status surfaces. Routed here by the gap triage bucket "Network & channels".
**Plan id:** `2026-12-18-network-channels`
**Foundation plan:** [2026-12-18-rust-frontend-egui-rewrite](../2026-12-18-rust-frontend-egui-rewrite.md)
**Old reference:** `frontend/` (React 19 + Tauri), strictly read-only.

**Goal:** Port the three network-facing workspaces into `rust-frontend/` as egui 0.38 views over pure, tested `ui-core` logic and typed `ui-api` models, preserving every honesty rule of the old UI: a failed read is never an empty list, a count appears only when its read answered, "disabled" is not "no traffic", "bounded" is not "complete", a paste preview never promises redeemability, and remote text is data that is never executed.

**Architecture:** `ui-api` owns the wire models and one client per plane (`ChannelsClient`, `PeerNetworkClient`, `ExternalAlphaClient`, `PhoenixLinkClient`, `ConnectivityClient`) over the foundation `ApiClient`, with every route a template from `[api.routes]`. `ui-core::network` owns the pure logic: per-domain read state over the shared `ui-core::read::ReadState<T>`, the channel/provider/credential model, the peer roster and topology model, the invite grammar mirror, QR matrix runs and scan cadence, connectivity view words, the Phoenix Link inbox model, the External Alpha index/search/transcript/forensics projections, and the four section state machines (`ChannelsState`, `PeersState`, `ExternalState`, `LinkState`). `ui-sections::network` owns only egui composition over `ui-design` primitives inside `ScreenContext`. Views hold no business state: the four states live in `AppState`, and panels emit typed actions.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_extras 0.38; egui_kittest 0.38 (tests only); serde + toml + serde_json; reqwest + tokio reached only through `ui-api`; pure-Rust QR codec crates `qrcode` (encode) and `rqrr` (decode) added at the workspace owner after review - no JavaScript codec. No camera-capture dependency: the browser camera scanner is not ported, and paste plus image-file decode cover the same connection string.

**Spec:** Old reference paths `frontend/src/components/sections/{ChannelsSection,PeerNetworkSection,PeerConnectPanel,ExternalAlphaSection,PhoenixLinkPanel}.tsx` and `frontend/src/lib/{channels,peer-network,invite,phoenix-link,external-alpha,network,qr-encode,qr-decode,qr-scan-loop}.ts`; foundation plan Global Constraints, File Structure, Soft-Coding Policy and Task 12; gap triage and ownership rulings in `.superpowers/sdd/2026-12-18-rust-frontend-egui-rewrite/` (binding names: `ReadState<T>`, `AppHarness`, `SectionResponse`).

## Global Constraints

- **Soft coding only:** no environment-specific value, color, size, radius, font, motion constant, user-visible string, route, endpoint, port, timeout, retry count, limit, diagnostic code, feature toggle or policy path appears as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`. Structural literals (Rust type and enum names, TOML keys, JSON field names, protocol constants, fixture file names, test expectations) are allowed and documented where non-obvious.
- Rust 1.99.1 through `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- `frontend/` is read-only reference; nothing here edits it, and `readonly-guard` proves `git status --porcelain -- frontend` is unchanged against the recorded baseline.
- No embedded storage: every read and write goes through `ui-api`'s HTTP client to the external Phoenix gateway.
- No commits: this plan stops at the verification step; committing needs separate operator authorization. Cargo runs with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

## Review Focus

1. **Read honesty** - one failed domain never blanks another; a count appears only when its read answered; an unavailable Phoenix Link inbox is not an empty one; an off peer plane is not "no traffic"; a bounded transcript says it is bounded.
2. **Paste and QR trust boundary** - the invite mirror names the offending field but never decides redeemability; decoded image text is untrusted; no invite, pairing code or secret is logged; a refused paste leaves the textarea usable.
3. **Exactly-once actions** - one in-flight request per (action, id) behind a synchronous lock; rotate, unlink and publish are confirmed; stale search or transcript answers never paint under a newer selection.
4. **Untrusted remote text** - peer, transcript and Phoenix Link text renders as bounded plain text, never markdown, HTML or auto-opened links; a missing stamp, count or recipient stays absent, never zero or blank.
5. **Poll churn and long lists** - the 7 s peer and 10 s external polls replace snapshots instead of appending, hidden tabs do not poll, and transcripts, events, contacts and messages stay inside their configured caps.

## Old-reference inventory

- `sections/ChannelsSection.tsx` - four domains (roster, chat apps, active links, Feishu/Lark), one read error and one skeleton per domain, per-action busy map, provider catalog and credential form, connect/activate/restart/unlink with confirmation, bounded Lark JSON preview.
- `sections/PeerNetworkSection.tsx` - four tabs (Network, Connect, Peers, Sessions), 7 s status/roster/conversation refresh, discovery pass, GitHub card publish, pairing-code reveal/rotate, peer search and trust changes, manual pair form, topology creation, session transcript with send and mark-read.
- `sections/PeerConnectPanel.tsx` - share/join tabs, full versus address-only invite, copy controls, QR display, paste routing (invite text intercepts, other text falls through), preview and redeemability, manual endpoint/code pair, screenshot decode, live camera scan.
- `sections/ExternalAlphaSection.tsx` - five subtabs (Overview, Conversations, Search, Live timeline, Forensics), 10 s index poll, conversation selection and transcript, generation-guarded search, lazy analytics, peer-event snapshot with auto-refresh, per-reply-run forensics and trace, export, Phoenix Link panel; the unused `chatOnly` prop has no caller and is not ported.
- `sections/PhoenixLinkPanel.tsx` - identity read/create, derived contacts, inbox availability note, grouped newest-first messages, send form, always-visible trust note.
- `lib/channels.ts` - typed channel client; roster map-versus-array folding; running derivation from an explicit flag or enabled-and-not-unavailable.
- `lib/peer-network.ts` - typed peer client: status, peers, discovery, pairing, invites, trust, conversations, messages, read receipts.
- `lib/invite.ts` - connection-string grammar mirror with field-named refusals, advisory expiry, redeemability problem and human expiry sentences.
- `lib/qr-encode.ts`, `lib/qr-decode.ts`, `lib/qr-scan-loop.ts` - QR matrix and SVG path, decode limits and stage report, 5 Hz scan cadence.
- `lib/phoenix-link.ts` - identity, inbox, contacts and send with "not configured" distinguished from a real failure, plus in-flight request sharing.
- `lib/external-alpha.ts` - transcript index, transcript, search, analytics, turn forensics, trace, export and peer-event snapshot with null-preserving coercions.
- `lib/network.ts` - connectivity read and the strip's view sentences; the single source for latency/dash/stale wording.
- `lib/workspace-view.ts` - the three view registrations (`peers`, `external-alpha`, `channels`) with labels, blurbs and rail order.
- Consumed, not owned: `lib/http.ts`, `lib/time.ts`, `lib/api-envelope.ts`, `lib/use-copy-button.ts`, `lib/use-notice.ts`, `components/{ui,patterns}`; `lib/comm.ts` and `lib/sse-channel.ts` belong to the Messages plan; `lib/network-wait.ts` belongs to Chat; `sections/VitalsSection.tsx` and `components/WorkspaceVitals.tsx` consume the connectivity model (Home & Observability renders it, this plan owns it).

## Typed API models for `ui-api`

New modules `ui_api::{channels, peers, external, phoenix_link, connectivity}`; extend `ui_api::models` only for rows shared with another subsystem. `JsonMap` below is `BTreeMap<String, serde_json::Value>`. Every absent field is `Option`, and every open server word is kept verbatim as `String` or `Unknown(String)`; nothing is snapped to a known state. Each model derives `Debug, Clone, PartialEq, Deserialize`.

| Model | Fields |
|---|---|
| `ChannelState` / `ChannelConnection` | state `name`, `enabled`, `connected`, `status`; connection `id`, `provider`, `label`, `status` |
| `ChannelCredentialField` / `ChannelProvider` / `ChannelProviderCatalog` | field `name`, `label`, `field_type`, `required`; provider `id`, `name`, `description`, `configured`, `connectable: Option<bool>`, `unavailable_reason: Option<String>`, `credential_fields`, `credential_values: BTreeMap<String, String>`; catalog `enabled: Option<bool>`, `providers` |
| `ChannelConnectOutcome` / `ChannelActivateOutcome` / `ChannelRuntimeConfigResult` | connect `mode: Option<String>`, `url: Option<String>`, `code: Option<String>`, `instruction: Option<String>` (aliases folded at the client); activate `health: Option<String>`; config `provider`, `configured` |
| `LarkStatus` | `fields: JsonMap` - unknown server keys preserved verbatim; an empty map is "reported nothing", not a failed read |
| `PeerNetworkStatus` / `PeerIdentity` / `DiscoveryProvider` / `PeerPersistence` | status `enabled: Option<bool>`, `identity`, `discovery: BTreeMap<String, DiscoveryProvider>`, `transports: JsonMap`, `persistence`, `pairing_code: Option<String>`, `limits: BTreeMap<String, f64>`; identity `agent_id: Option<String>`, `name: Option<String>`, `extra: JsonMap`; discovery `running: Option<bool>`, `available: Option<bool>`, `detail: Option<String>`, `extra: JsonMap`; persistence `backend: Option<String>`, `extra: JsonMap` |
| `Peer` | `agent_id`, `name`, `description`, `version`, `url`, `websocket_url: Option<String>`, `preferred_transport`, `capabilities: Vec<String>`, `skills: Vec<serde_json::Value>`, `source`, `trust`, `first_seen`, `last_seen`, `paired_at: Option<String>`, `card: JsonMap` |
| `PeerDelivery` / `PeerMessage` | delivery `recipient_id`, `status`, `transport: Option<String>`, `error: Option<String>`, `delivered_at: Option<String>`, `read_at: Option<String>`, `attempt_count: Option<u64>`, `last_attempt_at: Option<String>`, `next_attempt_at: Option<String>`; message `message_id`, `conversation_id`, `sender_id`, `recipients`, `kind`, `text`, `payload: JsonMap`, `status`, `direction`, `created_at`, `delivered_at`, `read_at`, `delivery_error`, `deliveries` |
| `PeerPairing` / `PeerTrustState` / `PeerAutoReplyState` / `PeerDetail` | pairing `peer_id`, `state`, `scope`, `hide_from_ui`, `paired_at`, `revoked_at: Option<String>`; trust `peer_id`, `trust`, `note: Option<String>`, `updated_at: Option<String>`; auto-reply `peer_id`, `enabled`, `updated_at: Option<String>`; detail `peer_id`, `pairing: Option<PeerPairing>`, `trust: Option<PeerTrustState>`, `auto_reply: Option<PeerAutoReplyState>` |
| `PeerInvite` / `InviteSummary` / `RedeemInviteResult` | invite `invite`, `includes_pairing_code`, `single_use`, `epoch: Option<u64>`, `expires_at: Option<u64>`, `summary`, `note`; summary `agent_id`, `name: Option<String>`, `url`, `websocket_url: Option<String>`, `expires_at: Option<u64>`, `epoch: Option<u64>`, `has_pairing_code`; redeem `agent_id`, `name: Option<String>`, `url`, `epoch: Option<u64>`, `note`, `peer: Option<Peer>` |
| `PeerConversation` / `PeerConversationMode` | conversation `conversation_id`, `mode`, `title`, `status`, `participants`, `metadata: JsonMap`, `created_at`, `updated_at`; mode `Direct`, `OneToMany`, `ManyToOne`, `ManyToMany`, `Broadcast`, `Inbox`, `Unknown(String)` |
| `PairingCode` | `pairing_code: Option<String>` - absence is a typed refusal in the core, never an empty string |
| `TranscriptRole` / `TranscriptSide` / `TranscriptEntry` / `TranscriptDelivery` / `TranscriptToolCall` | role `PeerMessage`, `LocalReply`, `LocalEvent`; side `Peer`, `Local`; entry `entry_id`, `role`, `side`, `sender_id: Option<String>`, `recipients`, `kind`, `text`, `payload: JsonMap`, `status: Option<String>`, `created_at: Option<String>`, `delivered_at: Option<String>`, `read_at: Option<String>`, `delivery_error: Option<String>`, `deliveries`, `tool_calls`, `caller: Option<String>`, `latency_ms: Option<u64>`, `usage: Option<JsonMap>`, `thread_id: Option<String>`, `run_id: Option<String>`, `body: JsonMap`; delivery `recipient_id: Option<String>`, `status: Option<String>`, `transport: Option<String>`, `error: Option<String>`, `delivered_at: Option<String>`, `read_at: Option<String>`; tool call `id: Option<String>`, `name: Option<String>`, `args: JsonMap`, `status: Option<String>` |
| `TranscriptIndexEntry` / `TranscriptIndex` / `Transcript` / `TranscriptTurn` | index entry `conversation_id`, `peer_id: Option<String>`, `state: Option<String>`, `messages: Option<u64>`, `updated_at: Option<String>`; index `transcripts`, `count`, `enabled: Option<bool>`; transcript `conversation_id`, `conversation: JsonMap`, `peer_id: Option<String>`, `entries`, `count`, `truncated: Option<bool>`; turn `conversation_id`, `run_id`, `messages`, `count`, `events_truncated: Option<bool>` |
| `TranscriptSearchHit` / `TranscriptSearchResult` / `TranscriptAnalytics` | hit `message_id: Option<String>`, `conversation_id: Option<String>`, `peer_id: Option<String>`, `text: Option<String>`, `created_at: Option<String>`; result `query`, `hits`, `count`, `scan: Option<String>`, `empty_query`; analytics `totals: BTreeMap<String, u64>`, `conversations`, `modes`, `kinds`, `directions`, `statuses`, `fts_available`, `retention_days: Option<u64>` |
| `TraceEvent` / `TurnTrace` / `PeerEvent` / `PeerEventSnapshot` | trace event `event_id: Option<String>`, `seq: Option<u64>`, `kind: Option<String>`, `body: JsonMap`, `at: Option<String>`; turn trace `conversation_id`, `run_id`, `trace`, `count`, `note`; peer event `id: Option<String>`, `state: Option<String>`, `body: JsonMap`, `created_at: Option<String>`, `updated_at: Option<String>`; snapshot `events`, `count` |
| `PhoenixLinkIdentity` / `PhoenixLinkMessage` / `PhoenixLinkDirection` / `PhoenixLinkInbox` / `PhoenixLinkContact` / `PhoenixLinkContacts` / `PhoenixLinkIdentityInit` / `PhoenixLinkSendReceipt` | identity `handle`, `npub`, `public_key`, `name`, `enabled`, `relays`; message `id`, `from`, `to`, `to_addressed: Option<String>`, `text`, `at`, `read`, `direction`; direction `In`, `Out`; inbox `messages`, `count`, `unread`, `note`, `available`; contact `key`, `last_at`, `messages`, `unread`; contacts `contacts`, `available`, `note: Option<String>`; init `stored`, `secret_ref`, `handle`, `npub`, `public_key`, `next_step`; receipt `delivered`, `to` |
| `Connectivity` / `ConnectivityTarget` / `ConnectivityRetry` / `ConnectivityRecheck` / `ConnectivityParkedSessions` | connectivity `reported`, `reason`, `state: Option<String>`, `state_detail`, `allows_network_attempt: Option<bool>`, `latency_ms: Option<f64>`, `monitoring`, `observed_age_seconds: Option<f64>`, `targets`, `retry`, `parked_durability`, `parked_sessions: Option<ConnectivityParkedSessions>`, `recheck: Option<ConnectivityRecheck>`, `notes`; target `name`, `reachable`, `latency_ms: Option<f64>`, `failure_kind`, `detail`; retry `automatic`, `retrying`, `next_probe_seconds: Option<f64>`, `poll_interval_seconds: Option<f64>`, `backoff_max_seconds: Option<f64>`; recheck `performed`, `reason`, `detail`, `changed: Option<bool>`, `consecutive_agreeing: Option<u64>`, `confirmations_required: Option<u64>`; parked `reported`, `reason`, `detail`, `open_waits: Option<u64>`, `claimed: Option<u64>`, `resumed: Option<u64>`, `gave_up: Option<u64>` |

Clients return `Result<T, ApiError>` only; a response that cannot satisfy a model (for example a rotate without a pairing code) is a typed decode refusal at the client or a `PairingCode` with `None` handed to the core, never a fabricated value.

## Module layout

`crates/ui-core/src/network/`:
- `mod.rs` - re-exports only; no state.
- `config.rs` - `NetworkConfig` and the sub-configs; validation registered in `UiConfig::validate`.
- `routes.rs` - `NetworkRoutes` accessors over `[api.routes]` templates; rendering and percent-encoding.
- `read.rs` - `answered_count` over the shared `ReadState<T>`; no second read-state enum.
- `channels.rs` - `ChannelsTab`, `CHANNELS_TABS`, `ProviderCard`, `connect_hint`, `CredentialDraft`, `ChannelsBusy`, `ChannelsState`, `ChannelsAction`, `apply_channels_action`.
- `peers.rs` - `PeerTab`, `PEER_TABS`, `PeersState`, `PeersAction`, `PeerFilter`, `filter_peers`, `trust_tone`, `discovery_word`, `peer_label`, `TopologyOption`, `TOPOLOGY_OPTIONS`, `conversation_form`, `delivery_summary`.
- `invite.rs` - `InviteField`, `ParsedInvite`, `InviteParseError`, `unwrap_pasted_text`, `looks_like_invite`, `parse_invite`, `looks_expired`, `redeemability_problem`, `describe_expiry`.
- `qr.rs` - `QrMatrix`, `QrRun`, `dark_runs`, `qr_view_box_size`, `QrDecodeLimits`, `QrDecodeStage`, `QrDecodeReport`, `validate_scan_image`, `is_scan_frame_due`.
- `connectivity.rs` - `ConnectivityView`, `ConnectivityTone`, `connectivity_view`.
- `link.rs` - `LinkPresence`, `LinkInboxView`, `counterparty`, `group_link_messages`, `contact_chips`, `SendProblem`, `LinkState`, `LinkAction`, `apply_link_action`.
- `external.rs` - `ExternalTab`, `EXTERNAL_TABS`, `ExternalState`, `ExternalAction`, `transcript_filter`, `conversation_title`, `role_label`, `search_state`, `analytics_tiles`, `reply_runs`, `event_rows`, `export_name`, `turn_metrics`.

`crates/ui-sections/src/network/`:
- `mod.rs` - `channels_section`, `peers_section`, `external_alpha_section`; registers `SectionId`s `channels`, `peers`, `external-alpha`.
- `shared.rs` - `domain_boundary`, `count_badge`, `notice_line`, `copy_control`, `tab_panel`; no second widget vocabulary.
- `channels/{mod,section,roster,apps,links,lark,credential_form}.rs` - page, four panels, credential form.
- `peers/{mod,section,network_tab,connect_tab,share,join,qr_view,peers_tab,pair_form,sessions_tab,conversation_view}.rs` - page, four tabs, share/join halves, QR painter, roster, manual pair, sessions.
- `external/{mod,section,overview,conversations,transcript,search,timeline,forensics,phoenix_link}.rs` - page, five subtabs, embedded link panel.

## TDD task list

Fixtures live under `rust-frontend/tests/fixtures/network/`. Each task creates its files and tests first, runs `cargo test -p <crate> --test <suite>`, implements, and reruns. Test names are exact and every asserted value is stated.

### Task 1: Network configuration, routes and shared read helpers

**Files:** Create `crates/ui-core/src/network/{mod,config,routes,read}.rs`, `crates/ui-core/tests/network_config.rs`; modify `crates/ui-core/src/{lib,config}.rs`, `rust-frontend/config/ui.toml` (`[network]`, `[api.routes]`), `rust-frontend/config/copy.toml` (`network.*`).
**Interfaces:** Produces `NetworkConfig`, `ChannelsConfig`, `PeersConfig`, `InviteConfig`, `QrConfig`, `ExternalConfig`, `LinkConfig`, `ConnectivityConfig`, `NetworkRoutes`, `answered_count`; consumes `UiConfig`, `ConfigError`, `ReadState<T>`.
**Tests (exact):** `shipped_network_config_validates` - `UiConfig::defaults()?.validate()` is `Ok` and channels tabs are `["roster","apps","links","lark"]`; `unknown_channel_tab_names_the_field` - tabs plus `"providers"` -> `ConfigError::Validation { field: "network.channels.tabs" }`; `zero_poll_interval_names_the_field` - peers `refresh_interval_ms = 0` -> field `"network.peers.refresh_interval_ms"`; `route_template_renders_an_encoded_path` - `peer_messages("atlas/peer")` -> `"/peer-network/conversations/atlas%2Fpeer/messages"` with no scheme or host; `invite_grammar_is_configuration` - prefix `"alpha://connect"`, version `"1"`, max length `4096`, clock skew `300`; `failed_read_has_no_count` - `ReadState::Failed("timeout")` -> `None`, `Ready(vec![])` -> `Some(0)`.

### Task 2: Channels read model, provider cards and exactly-once actions

**Files:** Create `crates/ui-core/src/network/channels.rs`, `crates/ui-core/tests/network_channels.rs`, fixture `network/channels_providers.json` (2 providers: slack with no `connectable`, discord with `connectable: false` and reason `"missing token"`); modify `network/mod.rs`, `config/ui.toml` (`[network.channels]`).
**Interfaces:** Produces `ChannelsTab`, `CHANNELS_TABS`, `ChannelsReads`, `ChannelsState`, `ChannelsAction`, `ChannelsBusy`, `ProviderCard`, `connect_hint`, `CredentialDraft`, `apply_channels_action`; consumes `ChannelState`, `ChannelProviderCatalog`, `ChannelConnection`, `ReadState<T>`.
**Tests (exact):** `failed_domain_hides_only_its_count` - roster failed, apps 2, links loading, lark failed -> counts `[None, Some(2), None, None]`; `answered_empty_roster_is_zero` - roster `[]` -> `Some(0)` and the "reports no channels" sentence; `running_count_is_not_the_roster_count` - 10 channels, 0 connected -> heading `"Channels (10) — 0 running"` plus the none-running sentence; `unknown_connectable_is_not_a_refusal` - slack -> Connect enabled with no reason line, discord -> disabled and `"missing token"` shown; `connect_hint_prefers_url_then_code_then_instruction` - `{url}` -> URL line, `{code}` -> code line, `{}` -> instruction line; `masked_secret_is_reposted_unchanged` - `"********"` untouched -> request carries `"********"`, edited -> the new value; `second_connect_is_refused_while_in_flight` - busy `connect:slack` -> begin false and transport called once; `unlink_is_confirmed_then_deleted_once` - request -> pending, cancel -> 0 calls, confirm -> 1 `DeleteConnection`.

### Task 3: Peer status, roster filter and session topology

**Files:** Create `crates/ui-core/src/network/peers.rs`, `crates/ui-core/tests/network_peers.rs`, fixtures `network/peer_status.json`, `network/peers.json`; modify `network/mod.rs`, `config/ui.toml` (`[network.peers]`).
**Interfaces:** Produces `PeerTab`, `PEER_TABS`, `PeersState`, `PeersAction`, `PeerFilter`, `filter_peers`, `trust_tone`, `discovery_word`, `peer_label`, `TopologyOption`, `TOPOLOGY_OPTIONS`, `conversation_form`, `delivery_summary`; consumes `PeerNetworkStatus`, `Peer`, `PeerConversation`, `PeerMessage`.
**Tests (exact):** `status_absent_is_unknown_not_disabled` - no status -> badge `"network state not reported"`, never `"network disabled"`; `peer_search_matches_four_fields` - needle `vision` matches a row only in capabilities, `atlas` matches a name; `filtered_empty_is_not_roster_empty` - 3 peers, 0 filtered -> title `"No peers match this search"` and hint names 3, 0 peers -> `"No peers reported"`; `trust_tone_preserves_unknown_words` - paired Green, blocked Red, discovered Amber, `"quarantined"` Gray with the word rendered; `discovery_absent_is_off` - `{}` -> `"off"`, running true -> `"running"`, available true only -> `"available"`; `topology_options_are_five_modes` - ids `["direct","one_to_many","many_to_one","many_to_many","broadcast"]` and `inbox` is not offered; `conversation_needs_one_participant` - 0 -> problem `"Choose at least one peer."`, 1 -> `None`; `delivery_attempts_absent_is_not_zero` - `attempt_count None` -> no attempts fragment, `Some(2)` -> `"2 attempts"`; `send_keeps_the_draft_until_the_server_row` - transport error -> text kept, success -> cleared and the row is the server copy.

### Task 4: Invite grammar mirror and redeemability

**Files:** Create `crates/ui-core/src/network/invite.rs`, `crates/ui-core/tests/network_invite.rs`; modify `network/mod.rs`, `config/ui.toml` (`[network.invite]`), `config/copy.toml` (`network.invite.*`).
**Interfaces:** Produces `InviteField`, `ParsedInvite`, `InviteParseError`, `unwrap_pasted_text`, `looks_like_invite`, `parse_invite`, `looks_expired`, `redeemability_problem`, `describe_expiry`; consumes `InviteConfig`, `CopyCatalog`.
**Tests (exact):** `wrapping_brackets_are_stripped` - `" <alpha://connect?v=1&a=x&u=http://h> "` -> starts with the prefix; `refusal_names_the_field` - missing `a` -> field `"agent id"` message `"is required"`, `u=ftp://h` -> `"gateway address"` and `"must start with http or https"`; `duplicate_and_unknown_fields_are_refused` - `a` twice -> `"agent id: appears more than once"`, `z=1` -> names `z` and the known list `v, a, u, w, n, e, ep, k`; `address_only_parses_but_cannot_redeem` - no `k` -> parse `Ok`, problem names the pairing code and is not a parse error; `expiry_is_advisory_and_boundary_exact` - now-300s -> not expired, now-301s -> expired with the `"looks expired"` problem; `expiry_sentence_uses_units` - now+30 -> `"expires in 30 seconds"`, now-120 -> `"expired 2 minutes ago"`, `None` -> `"no expiry reported"`; `embedded_credentials_are_refused` - `u=http://user:pass@host` -> `"gateway address: must not contain embedded credentials"`.

### Task 5: QR matrix runs, decode limits and scan cadence

**Files:** Create `crates/ui-core/src/network/qr.rs`, `crates/ui-core/tests/network_qr.rs`; modify `network/mod.rs`, `config/ui.toml` (`[network.qr]`), workspace `Cargo.toml` (`qrcode`, `rqrr`).
**Interfaces:** Produces `QrMatrix`, `QrEncodeError`, `encode_qr`, `qr_view_box_size`, `QrRun`, `dark_runs`, `QrDecodeLimits`, `validate_scan_image`, `QrDecodeStage`, `QrDecodeReport`, `decode_report`, `is_scan_frame_due`; consumes `QrConfig`.
**Tests (exact):** `quiet_zone_adds_eight_modules` - size 21 -> view box 29; `runs_merge_within_a_row_only` - rows `[[T,T,F,T],[T,F,F,F]]` -> `[(0,0,2),(0,3,1),(1,0,1)]`; `empty_payload_and_version_overflow_are_encode_errors` - `""` -> `"nothing to encode"`, a payload needing version 21 -> error names the maximum 20; `image_limits_are_checked_before_decode` - 4001x4000 -> `"that image is too large to scan safely"`, 20x20 -> `"that image is too small to contain a QR code"`; `scan_cadence_is_five_hz` - last `None` -> true, (1000,1199) -> false, (1000,1200) -> true, NaN now -> false; `decode_report_separates_geometry_from_payload` - no code found -> stage `Geometry` reason `"no readable QR code was found"`, an incomplete pixel buffer -> stage `Payload` with its own message; `encoded_matrix_round_trips` - encode `"alpha://connect?v=1"`, render at scale 4 with quiet zone 4, decode -> the same text.

### Task 6: Connectivity view model

**Files:** Create `crates/ui-core/src/network/connectivity.rs`, `crates/ui-core/tests/network_connectivity.rs`; modify `network/mod.rs`, `config/ui.toml` (`[network.connectivity]`), `config/copy.toml` (`network.connectivity.*`).
**Interfaces:** Produces `Connectivity`, `ConnectivityTarget`, `ConnectivityRetry`, `ConnectivityRecheck`, `ConnectivityParkedSessions`, `ConnectivityView`, `ConnectivityTone`, `connectivity_view`; consumes `ConnectivityConfig`, `CopyCatalog`.
**Tests (exact):** `failed_read_is_not_a_healthy_link` - `(None, true)` -> value `"—"`, label `"internet not reported"`, tone Gray, canRetry true, title contains `"NOT REPORTED"`; `not_measured_is_its_own_claim` - `reported: false`, reason `"probe disabled"` -> label `"internet not measured, not reported"`, canRetry false, detail names the reason; `unreported_latency_is_not_zero` - online, latency `None` -> value `"—"`, label `"internet, latency not reported"`; `latency_keeps_sub_millisecond_truth` - 0.4 -> `"0.4 ms"`, 9.6 -> `"9.6 ms"`, 18.4 -> `"18 ms"`; `unknown_is_never_offline` - state `"unknown"` -> tone Amber and title contains `"never reported as offline"`; `unrecognised_and_null_states_are_disclosed` - `"flaky"` -> value `"flaky"` label `"internet (state reported by the Gateway)"`, null -> value `"—"` label `"internet state not reported"`; `stale_reading_is_disclosed_at_the_boundary` - age 30 interval 10 -> no stale detail, age 31 -> detail contains `"31s old"`; `unreachable_targets_are_named` - dns unreachable -> detail contains `"Unreachable: dns."`.

### Task 7: Phoenix Link identity, inbox and counterparty model

**Files:** Create `crates/ui-core/src/network/link.rs`, `crates/ui-core/tests/network_link.rs`, fixture `network/phoenix_link_messages.json`; modify `network/mod.rs`, `config/ui.toml` (`[network.link]`).
**Interfaces:** Produces `LinkPresence`, `LinkInboxView`, `counterparty`, `group_link_messages`, `contact_chips`, `SendProblem`, `LinkState`, `LinkAction`, `apply_link_action`; consumes `PhoenixLinkIdentity`, `PhoenixLinkInbox`, `PhoenixLinkContact`.
**Tests (exact):** `unconfigured_is_off_not_an_error` - identity `None` plus the not-configured note -> presence Off and no error; `identity_failure_is_not_off` - identity `None` plus `"timed out"` -> presence Failed(`"timed out"`); `counterparty_prefers_the_addressed_form` - out to `"hex"` with `to_addressed "npub1x"` -> `"npub1x"`, absent -> `"hex"`, in from `""` to `"hex"` -> `"hex"`, both empty -> `"remote agent"`; `visible_messages_are_newest_first_and_capped` - 25 messages, cap 20 -> 20 rows, first is newest, groups ordered by their newest member; `group_header_marks_unread_once` - one unread visible row -> suffix `"· unread"` once, all read -> no suffix; `contact_chips_are_capped_and_labelled` - 20 contacts -> 12 chips and `"key ·2"` for 2 unread; `send_needs_address_and_body` - blank address -> problem and disabled, both set -> request text trimmed; `failed_send_keeps_the_draft` - transport error -> text unchanged and the error shown.

### Task 8: External Alpha index, selection and search generations

**Files:** Create `crates/ui-core/src/network/external.rs`, `crates/ui-core/tests/network_external_index.rs`, fixtures `network/transcript_index.json`, `network/transcript_analytics.json`; modify `network/mod.rs`, `config/ui.toml` (`[network.external]`).
**Interfaces:** Produces `ExternalTab`, `EXTERNAL_TABS`, `ExternalState`, `ExternalAction`, `transcript_filter`, `conversation_title`, `peer_label`, `role_label`, `analytics_tiles`, `search_state`; consumes `TranscriptIndex`, `TranscriptIndexEntry`, `TranscriptAnalytics`, `TranscriptSearchResult`.
**Tests (exact):** `index_filter_matches_id_peer_and_state` - `atlas` hits a row only through `peer_id`; `title_falls_back_to_the_conversation_id` - `{}` and `"  "` -> the id, `"Atlas"` -> `"Atlas"`; `peer_label_is_never_blank` - `None` -> `"Peer not reported"`; `stale_search_is_discarded` - generation 1 in flight, generation 2 starts, answer 1 -> discarded and spinner true, answer 2 -> shown and spinner false; `new_search_clears_the_old_answer_first` - 3 hits then a new query -> hits `None`, error `None`; `analytics_absence_is_not_zero` - totals without `messages` -> tile `"—"` plus `"not reported by server"`, retention `None` -> `"retention not reported"`; `selecting_a_conversation_drops_the_old_transcript` - atlas loaded, select borealis -> transcript `None` and error `None`.

### Task 9: External transcript, peer events and forensics projections

**Files:** Create `crates/ui-core/tests/network_external_transcript.rs`, fixtures `network/transcript.json`, `network/turn.json`, `network/turn_trace.json`, `network/peer_events.json`; modify `crates/ui-core/src/network/{external,mod}.rs`.
**Interfaces:** Produces `entry_side`, `is_peer`, `is_reply`, `delivery_badges`, `bounded_sentence`, `reply_runs`, `event_rows`, `export_name`, `export_guard`, `turn_metrics`; consumes `Transcript`, `TranscriptEntry`, `TurnTrace`, `PeerEvent`, `TranscriptTurn`.
**Tests (exact):** `direction_is_the_only_role_authority` - `"inbound"` -> PeerMessage/Peer, `"outbound"` -> LocalReply/Local, `""` -> LocalEvent/Local; `tool_receipts_are_not_speech` - empty text with one tool call -> `"No text on this entry."` plus the tool row, role unchanged; `fan_out_is_one_badge_per_recipient` - 2 deliveries -> `"a: delivered"` and `"b: failed"`, recipient `None` -> `"recipient: not reported"`; `a_bounded_transcript_says_so` - `Some(true)` -> banner, `None` -> no banner; `events_are_newest_first_and_bodies_are_kept` - 3 events -> reversed ids and a body key preserved; `forensics_runs_come_from_local_replies` - `[peer r1, reply r2, reply no run]` -> `["r2"]`; `export_needs_a_selection_and_names_it` - selected `None` -> refusal, `atlas` -> `"alpha-peer-transcript-atlas.json"`; `turn_metrics_keep_unreported_absent` - count `None` -> `"not reported"`, messages 2 -> `2`.

### Task 10: Channels section view

**Files:** Create `crates/ui-sections/src/network/{mod,shared}.rs`, `crates/ui-sections/src/network/channels/{mod,section,roster,apps,links,lark,credential_form}.rs`, `crates/ui-sections/tests/network_channels.rs`; modify `crates/ui-sections/src/lib.rs`, `config/ui.toml` navigation (add `channels`).
**Interfaces:** Produces `channels_section(&mut ScreenContext<'_>) -> SectionResponse`, `roster_panel`, `apps_panel`, `links_panel`, `lark_panel`, `credential_form`; consumes `ChannelsState`, `ChannelsAction`, `ui-design` primitives.
**Tests (exact, `AppHarness`):** `section_registers_channels_id` - the registry resolves `channels`; `failed_roster_keeps_the_other_tabs` - roster `"timeout"`, apps 2 -> roster error node and apps count `"2"`; `count_absent_while_loading` - no count node on the roster tab; `zero_running_roster_is_stated` - `"Channels (10) — 0 running"` plus the sentence; `provider_refusal_disables_connect` - `connectable: false` with `"missing token"` -> Connect disabled and the reason shown; `credential_form_lists_server_fields_in_order` - `[token, workspace]` -> 2 inputs in order with the masked value `"********"`; `unlink_confirms_before_delete` - click -> dialog, cancel -> 0 calls, confirm -> 1; `lark_preview_is_bounded_and_labelled` - 3000-char JSON -> at most 2000 chars plus the bounded sentence.

### Task 11: Peers view - network tab, share and join

**Files:** Create `crates/ui-sections/src/network/peers/{mod,section,network_tab,connect_tab,share,join,qr_view}.rs`, `crates/ui-sections/tests/network_peers_connect.rs`, fixture `network/invite_full.txt`; modify `crates/ui-sections/src/lib.rs`, `config/ui.toml` navigation (add `peers`).
**Interfaces:** Produces `peers_section`, `network_tab`, `connect_tab`, `share_invite`, `join_invite`, `qr_view`, `pairing_code_row`; consumes `PeersState`, `PeersAction`, `InviteConfig`, `QrConfig`.
**Tests (exact, `AppHarness`):** `section_registers_peers_id`; `disabled_plane_warns_and_blocks_minting` - enabled false -> warning and mint disabled; `minting_happens_once_per_mount` - 3 repaints -> 1 invite request; `invite_badge_distinguishes_secret_from_public` - includes code -> amber `"contains your pairing code"`, else green `"safe to share publicly"`; `paste_previews_before_connect` - full invite -> preview name/id/url with Connect enabled, address-only -> Connect disabled with the pairing-code problem; `manual_pair_needs_sixteen_chars` - 15 -> disabled, 16 -> enabled; `pairing_code_reveal_and_rotate` - hidden, reveal -> code plus copy, rotate -> confirm dialog (cancel 0 calls, confirm 1); `tab_counts_wait_for_the_roster` - no status -> no counts, 2 peers and 1 conversation -> `"2"` and `"1"`.

### Task 12: Peers view - roster, sessions and conversation

**Files:** Create `crates/ui-sections/src/network/peers/{peers_tab,pair_form,sessions_tab,conversation_view}.rs`, `crates/ui-sections/tests/network_peers_sessions.rs`; modify `config/ui.toml` (`[network.peers]` message cap and Enter-to-send toggle).
**Interfaces:** Produces `peers_tab`, `pair_form`, `sessions_tab`, `conversation_view`, `SendAction`; consumes `PeersState`, `TOPOLOGY_OPTIONS`, `PeerConversation`, `PeerMessage`.
**Tests (exact, `AppHarness`):** `participant_toggle_keeps_selection_order` - pick b then a -> `["b","a"]`, unpick b -> `["a"]`; `create_is_disabled_without_a_participant`; `conversation_row_states_mode_participants_and_status` - `"2 participants · active"` plus the mode badge; `failed_conversation_read_is_not_empty` - error -> error node with the reason, no `"No messages yet"`; `empty_conversation_points_at_the_first_send` - 0 messages -> title and hint; `enter_sends_and_shift_enter_does_not` - Enter -> 1 send, Shift+Enter -> 0 and the draft keeps a newline; `inbound_unread_is_marked_once` - inbound unread -> 1 call, again -> 0, outbound -> 0; `peer_row_without_description_or_skills_is_worded` - `""` -> `"No description supplied."`, `[]` -> `"none declared"`.

### Task 13: External Alpha view and Phoenix Link panel

**Files:** Create `crates/ui-sections/src/network/external/{mod,section,overview,conversations,transcript,search,timeline,forensics,phoenix_link}.rs`, `crates/ui-sections/tests/network_external.rs`; modify `crates/ui-sections/src/lib.rs`, `config/ui.toml` navigation (add `external-alpha`), `config/copy.toml` (`network.external.*`, `network.link.*`).
**Interfaces:** Produces `external_alpha_section`, `overview`, `conversations`, `transcript`, `search`, `timeline`, `forensics`, `phoenix_link_panel`; consumes `ExternalState`, `LinkState`, `ui-design` primitives.
**Tests (exact, `AppHarness`):** `section_registers_external_alpha_id`; `plane_off_is_not_no_traffic` - enabled false -> notice before the empty index; `index_failure_is_not_an_empty_state` - error -> ErrorBox with the reason, no `"No cross-installation conversations"`; `search_states_are_bounded_and_a_miss_is_not_proof` - scan sentence verbatim and a 0-hit hint containing `"not proof"`; `truncated_transcript_names_export` - truncated -> notice mentions Export; `timeline_toggle_sets_ten_second_polling` - badge `"Re-reading every 10s"` and interval from config `10000`; `link_unavailable_note_replaces_the_empty_inbox` - available false with a note -> note, no `"No remote messages yet"`; `link_trust_note_always_renders`; `contact_chip_addresses_the_send_field` - click `npub1x` -> To field is `npub1x`.

### Task 14: Snapshots, diagnostics and agent stories

**Files:** Create `crates/ui-sections/tests/network_snapshots.rs`, `rust-frontend/tests/scripts/{channels_connect_flow,peer_invite_flow,external_transcript_flow}.json`; no configuration change (stories reuse `[network.limits]` and `[verification]`).
**Interfaces:** Consumes `AppHarness`, `SnapshotStore`, `phoenix-ui-verify --script`; produces no new public API.
**Tests (exact):** `network_snapshot_matrix_has_no_diagnostics` - every combination below yields an empty `diagnose` for every configured code; `channels_story_connects_once` - two quick Connect clicks -> 1 connect request; `peer_story_pastes_and_connects` - paste `invite_full.txt` -> preview, Connect -> 1 redeem and a roster re-read; `external_story_search_discards_the_older_answer` - 2 searches, answer 2 arrives first, then answer 1 -> only answer 2 is rendered.

## Snapshot matrix

- Themes: `phoenix-dark`, `phoenix-light` (`config/themes/*.toml`).
- Scales (`pixels_per_point`): `1.0`, `1.5`, `2.0`.
- Viewports: `1400x900` (default window), `1024x768`, `760x600`.
- Each row is two combinations (one per theme); 9 rows = 18 combinations per screen.

| Viewport | Scale | Themes | Suffix |
|---|---|---|---|
| 1400x900 | 1.0 | dark, light | `1.0_1400x900` |
| 1400x900 | 1.5 | dark, light | `1.5_1400x900` |
| 1400x900 | 2.0 | dark, light | `2.0_1400x900` |
| 1024x768 | 1.0 | dark, light | `1.0_1024x768` |
| 1024x768 | 1.5 | dark, light | `1.5_1024x768` |
| 1024x768 | 2.0 | dark, light | `2.0_1024x768` |
| 760x600 | 1.0 | dark, light | `1.0_760x600` |
| 760x600 | 1.5 | dark, light | `1.5_760x600` |
| 760x600 | 2.0 | dark, light | `2.0_760x600` |

- **Tier A, all 18 combinations (54 PNGs):** `channels_roster`, `peers_network`, `external_conversations`.
- **Tier B, dark+light at 1.0/1400x900 only (20 PNGs):** `channels_apps`, `channels_links`, `peers_connect_share`, `peers_connect_join`, `peers_sessions`, `external_overview`, `external_search`, `external_timeline`, `phoenix_link_panel`, `invite_qr`.
- Naming follows the configured `snapshot_name_template`: `network/phoenix-dark_1.0_1400x900_channels_roster.png`.
- Policy: threshold `0.6` and max failed pixels `0` from `[verification]`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **74 golden PNGs**.

## Acceptance criteria

- `cargo test --workspace` in `rust-frontend/` exits 0 with every Network & channels test counted (a filter matching nothing is a failure, not a pass).
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` exits 0 with no diagnostics from any configured code.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings in `ui-sections/src` or `ui-app/src`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- `cargo fmt --all --check`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings` and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` exit 0 in `rust-frontend/`; no new `unsafe`, `#[allow]`/`#[expect]`, `unwrap`/`expect`/`panic!`, and no suppressed diagnostics.
- All 74 snapshots reviewed against the matrix; no unreviewed `.new.png` remains.
- No hardcoded color, size, string, route, endpoint, timeout or limit in the new views; the audit is the proof, not a promise.

## Soft-coding table

| Value | Owner | Consumer |
|---|---|---|
| Tab ids and order (`channels` 4, `peers` 4, `external` 5), panel titles, per-tab skeleton rows | `[network.channels]`, `[network.peers]`, `[network.external]` + `config/copy.toml network.*` | tab models, views |
| Peer refresh `7000` ms, external index/events `10000` ms, notice `4000` ms, copied flash `1500` ms, QR scan `200` ms, connectivity stale multiplier `3` | `[network.timing]` | core, views |
| Transcript `1000`, index `50`/`200`, search `50`/`200`, peer messages `200`/`1000`, link inbox `100`, contacts `200`, visible link messages `20`, contact chips `12`, key truncation `16`, remote name `24`, Lark preview `2000`, pairing code display `48` | `[network.limits]` | ui-api clients, core |
| Invite prefix, version, max length `4096`, clock skew `300`, expiry unit thresholds `90`/`5400` | `[network.invite]` | `invite.rs` |
| QR quiet zone `4`, min/max version `1`/`20`, max image pixels `16000000`, max file bytes `20971520`, min dimension `21`, render scale `4` | `[network.qr]` | `qr.rs`, QR view |
| Route templates (channels, peers, transcripts, Phoenix Link, connectivity) | `[api.routes]` in `ui.toml` as templates, never literals | `ui_api::*` clients |
| Trust, discovery, connectivity, delivery, direction and topology tones | `config/themes/*.toml` via `TokenSet` (extend `ui-design` tokens, never inline) | every network view |
| Every label, badge, empty state, error, hint, warning, scan sentence, trust note | `config/copy.toml network.*` | `CopyCatalog::get` |
| Snapshot dir, story dir, fixture dir, diagnostic codes, threshold, max failed pixels | `[verification]` (existing) | `ui-verify` |

## Foundation integration points

- `UiConfig` - adds `NetworkConfig` under `[network]` at the owner (`ui-core::config`), plus route templates under `[api.routes]`; never a second config file. Navigation entries `peers`, `external-alpha` and `channels` are added to `[navigation] entries` by the integration owner (foundation owns the file).
- `TokenSet` - every visual value; new semantic tones (trust, discovery, connectivity, delivery, direction, topology) are added to `ui-design::tokens` and both theme TOMLs, never inline.
- `CopyCatalog` - every string; a missing key surfaces as `CopyError::Missing { key }`, never a fallback literal.
- `ScreenContext` - the three section functions receive `&mut ScreenContext<'_>` and borrow `ui`, `tokens`, `copy`, `state`, `limits`; it is never stored in a struct.
- `AppHarness` - `ui_verify::harness::AppHarness::from_parts(config, tokens, copy, state, reader)` drives every flow, diagnostic and snapshot; no bespoke harness.
- `SectionId`/`SectionRegistry` - `peers`, `external-alpha` and `channels` are registered renderers and resolve from `config/ui.toml` navigation, not a hardcoded list.
- `ApiClient` - the only HTTP boundary; `ui-sections` holds no `reqwest`, no raw URL and no JSON decoding.
- `AppState` - holds `channels`, `peers`, `external` and `link`; panels receive them through `ScreenContext` and emit typed actions.
- `ReadState<T>` - the one generic read state from `ui-core::read`; this plan adds only `answered_count`, never a second enum.
- Connectivity ownership - the gap triage routes `lib/network.ts` here; the Home & Observability Vitals tab consumes `ui_core::network::connectivity::ConnectivityView` instead of defining its own `ConnectivityWords`, and the integrator reconciles that duplicate at the owner.
- No Network module redefines any of these; extensions happen at the named owner and keep the foundation names.
