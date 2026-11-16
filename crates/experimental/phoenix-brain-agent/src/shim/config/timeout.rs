use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutTier {
    Provider,
    Agent,
    Default,
}

impl std::fmt::Display for TimeoutTier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            TimeoutTier::Provider => "[providers.<name>]",
            TimeoutTier::Agent => "[agent]",
            TimeoutTier::Default => "compiled default",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeoutResolution {
    pub effective: Option<u64>,
    pub tier: TimeoutTier,
    pub provider_zero: bool,
    pub agent_zero: bool,
}

impl TimeoutResolution {
    pub fn duration(&self) -> Option<Duration> {
        self.effective.map(Duration::from_secs)
    }

    pub fn override_duration(&self) -> Option<Duration> {
        match self.tier {
            TimeoutTier::Provider | TimeoutTier::Agent => self.duration(),
            TimeoutTier::Default => None,
        }
    }

    pub fn zero_note(&self) -> Option<&'static str> {
        match (self.provider_zero, self.agent_zero) {
            (true, true) => Some("[providers.<name>] and [agent] both carried 0"),
            (true, false) => Some("[providers.<name>] carried 0"),
            (false, true) => Some("[agent] carried 0"),
            (false, false) => None,
        }
    }
}

pub fn resolve_timeout(
    provider_value: Option<u64>,
    agent_value: Option<u64>,
    compiled_default: Option<u64>,
) -> TimeoutResolution {
    let skipped = TimeoutResolution {
        effective: None,
        tier: TimeoutTier::Default,
        provider_zero: provider_value == Some(0),
        agent_zero: agent_value == Some(0),
    };

    if let Some(secs) = usable(provider_value) {
        return TimeoutResolution {
            effective: Some(secs),
            tier: TimeoutTier::Provider,
            ..skipped
        };
    }
    if let Some(secs) = usable(agent_value) {
        return TimeoutResolution {
            effective: Some(secs),
            tier: TimeoutTier::Agent,
            ..skipped
        };
    }
    TimeoutResolution {
        effective: compiled_default,
        ..skipped
    }
}

fn usable(value: Option<u64>) -> Option<u64> {
    value.filter(|&s| s > 0)
}

pub fn resolve_thinking_loop(provider_value: Option<u64>, agent_value: u64) -> u64 {
    provider_value.unwrap_or(agent_value)
}
