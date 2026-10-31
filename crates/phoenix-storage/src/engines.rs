//! Recovered backend-neutral contracts; no database implementation.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryUtility {
    pub memory_id: String,
    pub hits: i64,
    pub helpful: i64,
    pub unhelpful: i64,
    pub updated_at: String,
}

impl MemoryUtility {
    pub fn score(&self) -> f64 {
        if self.hits == 0 {
            return 0.0;
        }
        let helpful = self.helpful as f64;
        let unhelpful = self.unhelpful as f64;
        (helpful - unhelpful) / self.hits as f64
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractionHealth {
    pub scope: String,
    pub status: String,
    pub source: Option<String>,
    pub model: Option<String>,
    pub captured: i64,
    pub rejected: i64,
    pub last_at: String,
}
