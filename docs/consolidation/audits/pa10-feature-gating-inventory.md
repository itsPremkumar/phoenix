# PA-10 feature gating inventory

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: audit · Date: 2026-12-06 · Plan: `docs/superpowers/plans/2026-12-06-dev-production-separation.md` (58528da3)

Scope: `code-mode`, `computer` and `multimodal` in the three crates that carry the
PA-10 surface: `phoenix-cli`, `phoenix-host-composition` and `phoenix-tools`.
This is a read-only inventory: no Rust source was changed.

## Method

Searched every source file of the three crates for the feature names, the
optional crates and their re-exported modules:

```text
rg 'code-mode|computer|multimodal' crates/hosts/phoenix-cli crates/hosts/phoenix-host-composition crates/plugins/tools/phoenix-tools
rg 'cfg\(.*feature ?= ?"(code-mode|computer|multimodal)"' <same trees>
rg 'phoenix_computer|phoenix_multimodal|phoenix_code_mode|code_mode::|computer::|multimodal::|vision::|audio::' <same trees>
```

A row is **guarded yes** only when every reference to the feature in that item is
inside `#[cfg(feature = ...)]` (or the module itself is only declared behind it).
A row is **guarded no** when any reference compiles unconditionally; a gated
re-export whose consumers are unguarded is recorded as *re-export only: yes,
consumers: no* and counts as **no** for the module as a whole.

`cargo check --no-default-features` was not run (shared cargo lock is busy in this
session). The unguarded references below are compile blockers by construction:
they name items that only exist when the feature is on.

## phoenix-cli

`src/lib.rs` declares eight top-level modules (`cli`, `cognitive`, `commands`,
`config`, `governance`, `ops`, `server`, `workspace`). None has a
`code-mode`/`computer`/`multimodal` cfg; the only feature cfg in the crate is
`tokio-console` in `src/main.rs:915`.

| Item | Feature | Guarded | Evidence |
|---|---|---|---|
| `src/lib.rs` module tree | all three | no | no cfg on any module declaration |
| `src/config/features.rs` | code-mode | no | reads `config.code_mode.mode` at 194-201 |
| `src/ops/capabilities.rs` | computer | no | lists `computer_observe`/`computer_act`; reads `tools.computer_control` at 515, 556-557 |
| `src/server/serve.rs` | multimodal | no | emits the `multimodal_request` event at 2511 |

The CLI's `Cargo.toml` only forwards the three features to
`phoenix-host-composition` and `phoenix-tools` (lines 26-29); it has no gated
source of its own.

## phoenix-host-composition

| Item | Feature | Guarded | Evidence |
|---|---|---|---|
| `src/lib.rs::code_mode_config` | code-mode | yes | function cfg at 217; call site cfg at 158 |
| `src/lib.rs::tool_policy_config` code-mode field | code-mode | yes | `#[cfg(feature = "code-mode")]` at 158 |
| `src/lib.rs::tool_policy_config` computer fields | computer | no | `computer_control`/`computer_allow_paste`/`computer_allowed_windows` set at 165-167 (plain config values, no `phoenix-computer` type) |
| `src/lib.rs::tool_policy_config` multimodal fields | multimodal | no | `vision_*`, `tts_*`, `stt_*` set unconditionally (122-139) |
| `src/lib.rs` computer tool-family bundle | computer | no | `phoenix.tools.computer` registered at 1290-1294; asserted at 1962 |

## phoenix-tools

`Cargo.toml` makes `phoenix-code-mode`, `phoenix-computer` and
`phoenix-multimodal` optional dependencies behind the matching features (14-16,
30, 46-47).

| Item | Feature | Guarded | Evidence |
|---|---|---|---|
| `src/lib.rs::mod code_mode` + `CODE_MODE_TOOL` re-export | code-mode | yes | 19-20, 51-52 |
| `src/lib.rs::ToolRegistry` code-mode surface (field, methods, spec, decision) | code-mode | yes | 199-200, 485-492, 876-877, 1193-1194, 1204-1210, 1559-1568, 2142-2150, 2252-2259, 2853-2896 |
| `src/lib.rs::ToolRegistry` construction | code-mode | no | `let code_mode = clamped_code_mode(config);` at 1584 and `code_mode,` at 1653 are outside cfg, while the function and field are gated |
| `src/handlers.rs` code-mode handler | code-mode | yes | 562, 691-692, 747-748 |
| `src/toolsets.rs` code toolset | code-mode | yes | 399-406 |
| `src/lib.rs` computer re-exports | computer | re-export only: yes, consumers: no | gated at 21-24, 67-68; unguarded consumers below |
| `src/lib.rs` computer policy, specs and dispatch | computer | no | specs 389-436, fields 870-872, construction 1183-1188 / 1643-1648, registration 1437-1440, executors 3316-3377 / 3378-3480 |
| `src/handlers.rs` computer handlers | computer | no | 389-405, 655-656, 822, 878 |
| `src/builtins.rs::COMPUTER_FAMILY` | computer | no | 101, 155-158 |
| `src/lib.rs` multimodal re-exports | multimodal | re-export only: yes, consumers: no | gated at 10-13, 47-48, 76-81; unguarded consumers below |
| `src/lib.rs` audio/vision config, specs and executors | multimodal | no | `audio_config` 355-373, policy 642-661, field 858, construction 1176 / 1636, specs 1428-1436, executors 3242-3314 / 3896-3942 |
| `src/handlers.rs` vision/TTS/STT handlers | multimodal | no | 344-362, 613-615, 727-729 |

## Summary

| Feature | Guarded yes | Unguarded no |
|---|---|---|
| code-mode | 6 | 3 |
| computer | 1 | 6 |
| multimodal | 1 | 4 |
| **Total** | **8** | **13** |

Per crate: `phoenix-cli` 0 guarded / 4 unguarded items (and 0 of 8 top-level
modules gated); `phoenix-host-composition` 2 / 3; `phoenix-tools` 6 / 6.

## Blockers to `--no-default-features`, in dependency order

1. `phoenix-tools` `src/lib.rs`: gate `audio_config`, the `audio` field, the
   `computer_policy`/`computer_last_capture` fields and their constructors,
   `computer_observe_spec`/`computer_act_spec`, `execute_*` for
   computer/vision/audio, and the `code_mode` binding at 1584 plus field init at
   1653 (use `#[cfg]` on the struct field and a cfg'd local).
2. `phoenix-tools` `src/handlers.rs`: gate the vision/TTS/STT and
   computer_observe/computer_act handler registrations (and their `all()`
   entries) with the same features that gate their executors.
3. `phoenix-tools` `src/builtins.rs`: gate `COMPUTER_FAMILY` and its bundle entry.
4. `phoenix-host-composition` `src/lib.rs`: gate the computer family bundle and
   the feature-specific `ToolPolicyConfig` fields once the tools fields are
   gated.
5. `phoenix-cli`: gate the capability listing, the feature-status read of
   `code_mode.mode`, and the `multimodal_request` event; no CLI module is gated
   today.

Each step should keep the plan's rule: never delete a feature, only isolate it,
and keep the subsystem's tests behind the same feature.
