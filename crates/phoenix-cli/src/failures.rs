//! `phoenix failures` — the taxonomy of why a node's work stopped.
//!
//! A run that fails says what happened in a free-form message. The taxonomy adds the class
//! and the rule that produced it, so an operator can see whether the work may be tried
//! again, whether a human has to look at it, and how the class was reached.

use anyhow::Result;
use phoenix_core::NodeFailureClass;

pub fn taxonomy(json: bool) -> Result<()> {
    if json {
        let rows = NodeFailureClass::all()
            .iter()
            .map(|class| {
                serde_json::json!({
                    "class": class.as_str(),
                    "rule": class.rule(),
                    "retryable": class.is_retryable(),
                    "needs_human": class.needs_human(),
                })
            })
            .collect::<Vec<_>>();
        for row in rows {
            println!("{}", serde_json::to_string(&row)?);
        }
        return Ok(());
    }
    println!(
        "{:<22} {:<10} {:<10} {}",
        "CLASS", "RETRYABLE", "NEEDS HUMAN", "RULE"
    );
    for class in NodeFailureClass::all() {
        println!(
            "{:<22} {:<10} {:<10} {}",
            class.as_str(),
            class.is_retryable(),
            class.needs_human(),
            class.rule()
        );
    }
    Ok(())
}
