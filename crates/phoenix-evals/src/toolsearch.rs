//! The tool-search harness.
//!
//! The tool-search bridge replaces the deferrable tools with three discovery tools. That
//! saves context, and it risks *losing* a tool: if the catalogue is rebuilt wrongly, or a
//! tool is deferred and never findable, the model simply cannot use it any more.
//!
//! This harness checks the property that matters: **every tool the registry knows about is
//! either visible or findable through the bridge.** A tool that is in neither state is a
//! capability the agent has lost.

use serde::{Deserialize, Serialize};

/// One case: a tool the harness expects to be reachable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchCase {
    /// The tool's name.
    pub name: String,
    /// Whether the tool is directly visible.
    pub visible: bool,
    /// Whether the bridge can find it.
    pub findable: bool,
}

/// The harness's report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchReport {
    /// The cases.
    pub cases: Vec<ToolSearchCase>,
    /// The tools that are neither visible nor findable.
    pub lost: Vec<String>,
    /// How many tools the catalogue holds.
    pub catalogue: usize,
    /// How many are directly visible.
    pub visible: usize,
    /// How many are behind the bridge.
    pub deferred: usize,
}

impl ToolSearchReport {
    /// Whether every tool is reachable.
    pub fn ok(&self) -> bool {
        self.lost.is_empty()
    }

    /// The fraction of the catalogue that is directly visible.
    pub fn visible_ratio(&self) -> f64 {
        if self.catalogue == 0 {
            return 1.0;
        }
        self.visible as f64 / self.catalogue as f64
    }
}

/// Run the harness over the catalogue.
///
/// `catalogue` is every tool the registry knows about, `visible` the ones the model is
/// sent, and `findable` the ones the bridge can reach. A tool that is in the catalogue and
/// in neither of the other two is a capability the agent has lost.
pub fn check(catalogue: &[String], visible: &[String], findable: &[String]) -> ToolSearchReport {
    let mut cases = Vec::new();
    let mut lost = Vec::new();
    let mut directly_visible = 0usize;
    let mut deferred = 0usize;
    for name in catalogue {
        let is_visible = visible.contains(name);
        let is_findable = findable.contains(name);
        if is_visible {
            directly_visible += 1;
        } else {
            deferred += 1;
        }
        if !is_visible && !is_findable {
            lost.push(name.clone());
        }
        cases.push(ToolSearchCase {
            name: name.clone(),
            visible: is_visible,
            findable: is_findable,
        });
    }
    ToolSearchReport {
        cases,
        lost,
        catalogue: catalogue.len(),
        visible: directly_visible,
        deferred,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_tool_that_is_visible_needs_no_bridge() {
        let report = check(
            &names(&["fs_read", "fs_write", "web_search"]),
            &names(&["fs_read", "fs_write"]),
            &names(&["web_search"]),
        );
        assert!(report.ok());
        assert_eq!(report.visible, 2);
        assert_eq!(report.deferred, 1);
        assert_eq!(report.visible_ratio(), 2.0 / 3.0);
    }

    #[test]
    fn a_tool_that_is_behind_the_bridge_is_still_reachable() {
        let report = check(
            &names(&["fs_read", "web_search"]),
            &names(&["fs_read"]),
            &names(&["web_search"]),
        );
        assert!(report.ok());
        assert!(report.lost.is_empty());
    }

    #[test]
    fn a_tool_that_is_neither_visible_nor_findable_is_lost() {
        let report = check(
            &names(&["fs_read", "web_search"]),
            &names(&["fs_read"]),
            &names(&["fs_read"]),
        );
        assert!(!report.ok());
        assert_eq!(report.lost, vec!["web_search".to_string()]);
    }

    #[test]
    fn an_empty_catalogue_is_fine() {
        let report = check(&[], &[], &[]);
        assert!(report.ok());
        assert_eq!(report.visible_ratio(), 1.0);
    }

    #[test]
    fn the_catalogue_counts_each_tool_once() {
        let report = check(
            &names(&["fs_read"]),
            &names(&["fs_read"]),
            &names(&["fs_read"]),
        );
        assert_eq!(report.catalogue, 1);
        assert_eq!(report.visible, 1);
        assert_eq!(report.deferred, 0);
    }
}
