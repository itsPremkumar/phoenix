use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Default)]
pub struct CooldownRegistry {
    until: Mutex<HashMap<String, Instant>>,
}

impl CooldownRegistry {
    pub fn park(&self, provider: &str, until: Instant) {
        let mut map = self.until.lock().unwrap_or_else(|p| p.into_inner());
        let slot = map.entry(provider.to_string()).or_insert(until);
        if until > *slot {
            *slot = until;
        }
    }

    pub fn is_cooling(&self, provider: &str) -> bool {
        let map = self.until.lock().unwrap_or_else(|p| p.into_inner());
        map.get(provider)
            .is_some_and(|until| *until > Instant::now())
    }

    pub fn has_record(&self, provider: &str) -> bool {
        let map = self.until.lock().unwrap_or_else(|p| p.into_inner());
        map.contains_key(provider)
    }
}
