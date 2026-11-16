use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchCase {
    pub name: String,
    pub visible: bool,
    pub findable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchReport {
    pub cases: Vec<ToolSearchCase>,
    pub lost: Vec<String>,
    pub catalogue: usize,
    pub visible: usize,
    pub deferred: usize,
}

impl ToolSearchReport {
    pub fn ok(&self) -> bool {
        self.lost.is_empty()
    }

    pub fn visible_ratio(&self) -> f64 {
        if self.catalogue == 0 {
            return 1.0;
        }
        self.visible as f64 / self.catalogue as f64
    }
}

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
