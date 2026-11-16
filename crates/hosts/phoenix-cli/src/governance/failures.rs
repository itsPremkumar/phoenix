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
