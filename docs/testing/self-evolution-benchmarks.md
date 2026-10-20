# Self-evolution evaluation and benchmark guide

## Dataset format

Use a fixed, human-curated JSONL file with independent task/rubric pairs and explicit splits. Keep holdout examples out of the candidate-generation evidence. Dataset bytes are hashed into each report for repeatability.

```json
{"task_input":"Review a small patch for correctness risks.","expected_behavior":"Identify concrete bugs, explain impact, and cite the relevant changed code. Do not invent findings.","split":"train","category":"code-review"}
{"task_input":"Summarize the main tradeoff in this design.","expected_behavior":"State the tradeoff, explain when each option fits, and avoid unsupported assumptions.","split":"holdout","category":"analysis"}
```

Do not include credentials or private conversation transcripts. User history is not mined by this subsystem.

## Metrics and gates

The judge scores correctness, procedure-following, and conciseness from 0 to 1. Composite quality is `0.5 * correctness + 0.3 * procedure + 0.2 * conciseness`. Reports include token use, latency, example count, dataset SHA-256, and provider cost when the provider supplies it. Candidate train quality and token use form the current two-objective Pareto frontier. Promotion requires a holdout increase above the configured threshold (default 0.01), explicit operator approval, and an unchanged source hash.

LLM-as-judge scores are noisy. Each example is run repeatedly (default 3, configurable from 2 to 10), and reports include the trial count, standard error, and a Student-t confidence interval based on per-trial split means. Promotion eligibility requires the candidate holdout lower bound to exceed the baseline upper bound plus the configured threshold. These small-sample intervals are a conservative screening aid, not a substitute for a larger independent benchmark. Evaluation uses the full `AgentRunner` with read-only workspace/skill tools and no shell, MCP, hooks, custom tools, or memory retrieval.

## Running verification

From the repository root:

```powershell
cargo fmt --all -- --check
cargo test -p phoenix-evolution
cargo test -p phoenix-cli
cargo clippy -p phoenix-evolution -p phoenix-cli --all-targets -- -D warnings
```

Record exact command results in the implementation report. A successful build does not prove that a live provider or external evaluation dataset is configured.

## Verification performed for this implementation

- `cargo check -p phoenix-evolution -p phoenix-cli` — passed.
- `cargo test -p phoenix-skills -p phoenix-tools -p phoenix-evolution` — passed: 4 skill tests, 42 tool tests, 2 evolution unit tests, and 5 evolution workflow tests. One interactive-session test was flaky in the parallel run and passed when rerun alone.
- `cargo clippy -p phoenix-evolution -p phoenix-cli -p phoenix-storage --all-targets` — passed with warnings already present elsewhere in Phoenix; no evolution-crate warnings remain.
- `rustfmt --edition 2021 --check` on the new modules and CLI parser — passed. Workspace-wide `cargo fmt --all -- --check` reports formatting differences in pre-existing, untouched workspace files.
- `cargo run -q -p phoenix-cli -- evolve run --help` — passed; CLI flags and required inputs are displayed.
