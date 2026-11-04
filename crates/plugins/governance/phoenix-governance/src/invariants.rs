//! Invariant registry and runtime verification for governance.

use phoenix_core::invariants::{InvariantCheck, InvariantRegistry};

/// Build the registry of runtime safety checks.
pub fn build_registry() -> InvariantRegistry {
    let mut registry = InvariantRegistry::new();

    registry.register(InvariantCheck::new(
        "core.failure.taxonomy",
        "every failure class has a rule and a name that reads back",
        || {
            let mut broken = Vec::new();
            for class in phoenix_core::NodeFailureClass::all() {
                if class.rule().trim().is_empty() {
                    broken.push(format!("{} has no rule", class.as_str()));
                }
                if phoenix_core::NodeFailureClass::parse(class.as_str()).is_none() {
                    broken.push(format!("{} does not read back", class.as_str()));
                }
            }
            if broken.is_empty() {
                Ok(())
            } else {
                Err(broken.join(", "))
            }
        },
    ));

    registry
}
