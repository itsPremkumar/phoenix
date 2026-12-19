# Vendored bubblewrap

- Upstream: https://github.com/containers/bubblewrap
- Tag: v0.13.1
- Commit: 362936aea0d5c6e70f7af75d2d44b5a914cb4ba2
- Licence: LGPL-2.1-or-later (see COPYING.LIB)

Vendored for `phoenix-security`'s build script
(`crates/platform/security/phoenix-security/build.rs`), which compiles
`bubblewrap.c`, `bind-mount.c`, `network.c` and `utils.c` into the
`bwrap` helper binary. The full upstream `src/` tree is kept so headers
resolve.

To update: clone the new tag, re-copy `src/` and `COPYING` here, and
update this file.
