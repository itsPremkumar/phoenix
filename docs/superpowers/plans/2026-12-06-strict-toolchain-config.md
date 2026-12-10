# Strict toolchain configuration (2026-12-06)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Goal: add the strict, non-invasive toolchain configuration files without a mass
reformat and without running `cargo` (the shared `C:\phx-t` build lock was busy in
another lane).

## Files

### `rust-toolchain.toml`

- `channel` is **unchanged**: `1.99.1-x86_64-pc-windows-msvc`. The repo
  single-sources this pin (`config/versions.json`, enforced by
  `phoenix-config`'s `toolchain_pins_agree` test), so it must not move here.
- Added `components = ["rustfmt", "clippy", "rust-src"]`: formatting, linting and
  source-based tooling are part of the gate, and `rust-src` is needed for
  rust-analyzer/`cargo doc` navigation.
- `profile = "minimal"` kept: only the listed components are installed.

### `rustfmt.toml`

Stable-only options (nightly options would just warn on the pinned stable):

- `edition = "2021"`, `style_edition = "2021"` - kept from the existing file.
- `max_width = 100` - rustfmt's default, stated explicitly so the width is
  pinned rather than implied.
- `use_field_init_shorthand`, `use_try_shorthand` - kept.
- `force_explicit_abi = true` - always write `extern "C"`, never the implicit
  `extern` ABI; it is also rustfmt's default, so there is no churn.
- `newline_style = "Auto"` - the repository is LF-only
  (`.gitattributes`: `* text=auto eol=lf`, `core.autocrlf=false`), so `Auto`
  preserves LF. `Windows` would force CRLF and rewrite every file.

Validation: `rustfmt --edition 2021 --check --config-path rustfmt.toml` on three
files that were clean before the change (`incident/parse.rs`,
`incident/anomaly.rs`, `platform/identity.rs`) exits 0 - the new options add no
diffs. The repo is not rustfmt-clean everywhere (pre-existing drift, e.g.
`apps/downloader/src/main.rs`), which this config does not make worse.

### `deny.toml`

- `[graph] all-features = true` - audit the whole feature surface, matching the
  `--all-targets` build gates.
- `[advisories] version = 2`, `yanked = "deny"`, `ignore = []` - a yanked crate
  must be upgraded, not tolerated; no advisory ignores.
- `[licenses] version = 2`, `confidence-threshold = 0.9` - near-certain SPDX
  detection before a license is accepted; below that it is reviewed by hand.
- `allow` - the conservative SPDX set plus `Unicode-DFS-2016`, which is required
  because `finl_unicode`/`wezterm-bidi` use
  `(MIT OR Apache-2.0) AND Unicode-DFS-2016` expressions: an AND expression needs
  every term allowed. `OpenSSL` and `BSL-1.0` are allowed for future
  dependencies; they currently produce "license not encountered" warnings only.
- `[[licenses.clarify]]` + `[[licenses.exceptions]]` for the `surrealdb-*` 4.0.1
  crates - they ship a `LICENSE` file (Business Source License 1.1) but no SPDX
  field, and cargo-deny scores the text 0.87 (below the 0.9 threshold), so it
  reports them as unlicensed. `clarify` supplies `BUSL-1.1` with the LICENSE
  content hash (`0xd8f74b3a`); the per-crate exceptions scope the allow to
  SurrealDB instead of a blanket `BUSL-1.1` allow. All 10 LICENSE files are
  byte-identical (SHA-256 `C6CED8...262A`).
- `[[licenses.exceptions]]` for `webpki-roots`/`webpki-root-certs` -
  `CDLA-Permissive-2.0` covers the CA certificate data; scoped per crate rather
  than globally allowed.
- `[licenses.private] ignore = true` - kept; workspace crates are unpublished.
- `[bans] multiple-versions = "warn"`, `wildcards = "deny"`, `highlight = "all"`.
- `[sources] unknown-registry = "deny"`, `unknown-git = "deny"`, crates.io
  registry allowed, and both git sources in `Cargo.lock` pinned:
  `helix-editor/nucleo` (kept) and `bokuweb/docx-rs` (added).

Validation without a build (reads `Cargo.lock`/metadata only):

```powershell
cargo-deny --manifest-path Cargo.toml --locked check licenses  # ok
cargo-deny --manifest-path Cargo.toml --locked check sources   # ok
cargo-deny --manifest-path Cargo.toml --locked check bans      # FAILED: wildcards
cargo-deny --manifest-path Cargo.toml --locked --offline check advisories  # FAILED
```

- `licenses ok`, `sources ok`.
- `bans` fails with 142 `error[wildcard]` - every workspace path dependency
  without a `version` requirement has req `*` in cargo metadata. Fixing that is a
  `Cargo.toml` change owned by another lane; the strict setting is kept.
- `advisories` fails on pre-existing lockfile entries: yanked `nostr`,
  `nostr-sdk`, `pin-project-lite`, plus unmaintained `chrono`, `chrono-tz`,
  `humantime`, `paste`, `backoff`, `unsafe-libyaml`, `ttf-parser`, `zvariant`,
  `zvariant_derive`, `zbus_names`. Upgrading them is a `Cargo.lock` change owned
  by another lane; no ignores were added.
- `Cargo.lock` hash was verified unchanged before/after every run.

### `.config/nextest.toml`

- `[profile.default]`: `fail-fast = false` (report every failure), `retries = 0`
  (no hiding flakiness), `slow-timeout = { period = "60s", terminate-after = 3 }`
  (terminate a wedged test after ~180s), `leak-timeout = "500ms"`.
- `[profile.ci]`: `fail-fast = true`, `retries = 0`, `test-threads = "num-cpus"`;
  existing `failure-output = "immediate-final"` kept. Note: this changes the old
  CI values (`fail-fast = false`, `test-threads = 1`).
- The optional `[profile.default.junit]` block was omitted: `junit.xml` is not in
  `.gitignore`, so configuring it would create an untracked artifact on every
  run.
- Validation is TOML parse only (`python -c "import tomllib; ..."`); real
  validation needs `cargo nextest`, i.e. cargo - deferred.

### `.cargo/config.toml`

Only non-invasive additions; existing profiles, `[env]` and the `strict-clippy`
alias are kept:

- `[registries.crates-io] protocol = "sparse"` - sparse index, less network and
  disk than the git index.
- `[term] color = "auto"` - readable output in interactive and captured
  terminals.
- No `[net] offline`, no linker changes; there are no `rustflags` (and therefore
  no `-A`/`-Awarnings`) in the file, so nothing had to be removed.

## Validation summary

- TOML parse (`python 3.12 tomllib`): all five files OK.
- `rustfmt --check`: OK (no new diffs) on three previously clean files.
- `cargo-deny`: licenses/sources OK; bans/advisories fail on pre-existing
  manifest/lockfile issues outside this lane (no config weakening applied).
- `cargo` was not run; nextest/full cargo-deny gates remain for a lane that owns
  the build lock.
