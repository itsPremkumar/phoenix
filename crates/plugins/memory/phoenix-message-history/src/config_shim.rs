#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryPersistence {
    #[default]
    SaveAll,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    pub persistence: HistoryPersistence,
    pub max_bytes: Option<usize>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            persistence: HistoryPersistence::SaveAll,
            max_bytes: None,
        }
    }
}
