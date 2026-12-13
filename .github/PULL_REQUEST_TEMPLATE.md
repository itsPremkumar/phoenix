## Problem

<!-- What is broken or missing? Link the issue if one exists. -->

## Change

<!-- What did you change, and why this way? -->

## Evidence

<!--
Commands you ran and their results (exact command, feature set, target, exit code).
Do not claim success from source reading alone.
-->

```text
$ cargo ...
```

## Checklist

- [ ] Tests added or updated for the changed contract (including error paths).
- [ ] Documentation updated when behavior, configuration or architecture changed.
- [ ] No gate was weakened, no test skipped, no lint suppressed, no embedded database added.
- [ ] `docs/STATUS.md` was regenerated if the change affects its inputs (never hand-edited).
- [ ] No secrets, private data or live operator config are included.
- [ ] Unverified configurations are stated explicitly.

## Related

<!-- Issues, discussions, docs. -->
