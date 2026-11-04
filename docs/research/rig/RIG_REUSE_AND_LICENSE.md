# Rig Reuse and License

This document records the legal and provenance position for the Rig research and the
Phoenix-native implementation.

## 1. Upstream license

Rig `0.45.0` at commit `a9b6ff9b989d605c978e3dceb1e5dbfc8022503c` is licensed under the MIT
License:

```text
Copyright (c) 2024, Playgrounds Analytics Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

The full text was present at the repository root as `LICENSE` and is reproduced above for
the record.

## 2. What was actually used

The upstream clone was used to **read and understand architecture only**. Specifically:

- The workspace layout and crate boundaries were inspected.
- `rig-core` completion, catalog, error/effect, structured-output, vector-store, modality and
  observability modules were read.
- `rig-agent` builder, runner, hooks, tools, run policy, extractor and streaming modules were
  read.
- The MIT license and package metadata were recorded.

No Rig source file was copied into Phoenix. No Rig code was translated line-by-line into a
Phoenix file. No Rig crate is a Cargo dependency of Phoenix.

The Phoenix implementation was written against Phoenix's own types, configuration model,
error taxonomy, storage schema, tool policy, approvals and event stream. The behavior is
inspired by Rig's public architecture (capability checks before dispatch, retryability-driven
backoff, explicit fallback, hooks, structured-output contracts), but the code is
Phoenix-authored.

This is a conservative position: even where an idea is not copyrightable, Phoenix does not
reuse Rig's expression, names or file structure verbatim.

## 3. Dependency audit

The following were checked after implementation:

```text
rg -n "rig" Cargo.toml Cargo.lock crates/*/Cargo.toml
```

Expected result: no `rig`, `rig-core`, `rig-agent`, `rig-derive` or related package entry.
The only matches are Phoenix crate names or documentation/research references.

The upstream clone lives outside the production tree at
`C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\rig-upstream` and is not vendored, linked,
included or packaged. It can be deleted at any time without affecting the build.

## 4. File-level provenance

New Phoenix files:

| File | Provenance |
| --- | --- |
| `crates/plugins/models/phoenix-models/src/capabilities.rs` | Phoenix-authored; concept informed by Rig catalog/option validation |
| `crates/plugins/models/phoenix-models/src/retry.rs` | Phoenix-authored; concept informed by Rig retryability and `retry-after` handling |
| `crates/plugins/models/phoenix-models/src/structured.rs` | Phoenix-authored; concept informed by Rig structured-output contract |
| `crates/plugins/agents/phoenix-agent/src/middleware.rs` | Phoenix-authored; lifecycle informed by Rig agent hooks |
| `docs/research/rig/*.md` | Phoenix-authored research notes; quote only the upstream license and metadata |

Modified Phoenix files retain their existing provenance and authorship. No new
"adapted from Rig" source comment is warranted because no source was adapted.

## 5. Existing third-party notices are unchanged

Phoenix already documents adaptations from Swarms-RS, Prime Agent and Terax AI in
`THIRD_PARTY_NOTICES.md`. Those entries and their license files were not altered by this
work. The Rig work did not touch the adapted files' licensing position.

A research-attribution paragraph for Rig was added to `THIRD_PARTY_NOTICES.md`. It states
that Rig was reviewed for architecture and that no source was copied. This is attribution,
not a new source-code obligation.

## 6. Why not use the MIT license as a reason to copy

MIT permits copying with attribution, but permissive licensing does not make copying the right
engineering choice here:

- Rig targets edition 2024 and MSRV 1.97.1; Phoenix declares edition 2021 and MSRV 1.82.
- Rig's types (`CompletionRequest`, hook actions, catalog specs, vector-store traits) do not
  match Phoenix's types or safety model.
- Copying would create a second maintenance stream and require ongoing provenance tracking
  for every upstream change.
- The adopted behaviors are small and can be expressed more clearly in Phoenix's own
  architecture.

The MIT license remains relevant if a future change does reuse a Rig file. In that case the
copyright notice and permission notice must be retained, the file must be marked as adapted,
and `THIRD_PARTY_NOTICES.md` must be updated with the exact source path and commit.

## 7. Trademarks and endorsement

Phoenix does not use the Rig name or logo as branding, and nothing in this work implies that
the Rig authors endorse Phoenix. "Rig" is used descriptively in research documentation to
identify the upstream project.

## 8. Review checklist for future reuse

Before adding any Rig-derived source:

1. Record the exact upstream commit and file path.
2. Confirm the file's license (MIT at this commit, but verify per file and per dependency).
3. Preserve the copyright and permission notice.
4. Mark the Phoenix file as adapted in its header.
5. Add the source-to-Phoenix mapping to `THIRD_PARTY_NOTICES.md`.
6. Confirm the change does not add an unwanted Cargo dependency or feature.
7. Re-run the license/dependency audit.
