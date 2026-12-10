# Price-key collision proposal (needs operator sign-off)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


`scripts/generate-model-config.mjs` reports two case-insensitive pricing-key collisions.
Both are pairs of *distinct* authority entries whose ids differ only by case. No price
or id has been changed; this document proposes the resolution.

## Case 1 - `moark`

| canonical_id | upstream_name | context | max out | input | output |
|---|---|---|---|---|---|
| `moark/deepseek-v4-flash` | `deepseek-v4-flash` | 1,000,000 | 384,000 | 0.15 | 0.30 |
| `moark/DeepSeek-V4-Flash` | `DeepSeek-V4-Flash` | 1,000,000 | 384,000 | 0.50 | 0.50 |

**Risk:** high for billing. A case-insensitive lookup returns one of two entries whose
output price differs by 67%.

**Proposal:**
1. Keep both ids - they are upstream identities and renaming them would break resolution.
2. Make every pricing/limit lookup exact-match (case-sensitive). If a case-insensitive
   fallback exists, it must return an ambiguity error for this pair, never a silent pick.
3. Ask the provider (or the original `provider_metadata.json` source) which entry is
   current; retire the other only with that evidence.

## Case 2 - `nano-gpt`

| canonical_id | context | max out | input | output |
|---|---|---|---|---|
| `nano-gpt/moonshotai/kimi-k2-instruct` | 256,000 | 8,192 | 0.40 | 1.80 |
| `nano-gpt/moonshotai/Kimi-K2-Instruct` | 262,144 | 100,352 | 0.40 | 1.80 |

**Risk:** lower for billing (identical prices) but real for capability: the smaller
limits silently truncate context if the wrong entry is selected.

**Proposal:** reconcile the limits against the provider's published values; keep the id
whose `upstream_name` the provider actually serves and mark the other as an alias in
`[aliases]` rather than a second model entry.

## Acceptance test to add with the fix

```rust
#[test]
fn case_variant_model_ids_are_never_resolved_case_insensitively() {
    let catalog = shipped_catalog();
    assert!(catalog.model_by_id("moark/deepseek-v4-flash").is_some());
    assert!(catalog.model_by_id("moark/DeepSeek-V4-Flash").is_some());
    assert_ne!(
        catalog.model_by_id("moark/deepseek-v4-flash").unwrap().cost_per_million,
        catalog.model_by_id("moark/DeepSeek-V4-Flash").unwrap().cost_per_million,
        "the fixture only proves the point while the prices differ"
    );
}
```

If the catalogue is ever reconciled so both entries agree, the test stays valid; if one
entry is retired, replace it with an alias-resolution assertion.

## Status

- [ ] Operator sign-off on which `moark` entry is current
- [ ] `nano-gpt` limits reconciled against the provider
- [ ] Exact-match lookup test added
- [ ] `E_PRICE_KEY_COLLISION` advisory cleared (or kept with a written decision)
