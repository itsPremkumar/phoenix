#[derive(Debug, Clone)]
pub struct MemoryResult {
    pub path: String,
    pub snippet: String,
    pub rank: f64,
    pub corpus: &'static str,
}

pub(crate) const COLLECTION_MEMORY: &str = "memory";
pub(crate) const COLLECTION_BRAIN: &str = "brain";
pub(crate) const COLLECTION_EXTERNAL: &str = "external";
