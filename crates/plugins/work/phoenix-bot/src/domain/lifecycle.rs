use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::bot::{BotProfile, BotState};

/// One stored-bot operation a lifecycle transition needs, in execution order.
///
/// The names are the repository verbs, not the target states: `Wake` is the
/// only operation that moves a sleeping bot to active, and no operation puts a
/// bot to sleep at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotVerb {
    Resume,
    Wake,
    Pause,
    Archive,
}

/// The explicit transition table: for every `(state, paused, target)` it says
/// which repository verbs reach the target, or refuses with the reason.
///
/// A target is only admitted when the stored operations can actually reach it:
/// `wake_bot` moves sleeping -> active and `resume_bot` only clears the pause
/// flag, so asking a running bot to sleep is refused instead of being answered
/// with a 200 that leaves it active.
pub fn transition_plan(
    state: BotState,
    paused: bool,
    target: BotState,
) -> Result<Vec<BotVerb>, String> {
    use BotState::{Active, Archived, Sleeping, Suspended};
    match target {
        Active => match (state, paused) {
            (Active, false) => Ok(Vec::new()),
            (Active, true) => Ok(vec![BotVerb::Resume]),
            (Sleeping, false) => Ok(vec![BotVerb::Wake]),
            (Sleeping, true) => Ok(vec![BotVerb::Resume, BotVerb::Wake]),
            (Suspended, _) => {
                Err("the bot repository has no operation that clears the `suspended` state".into())
            }
            (Archived, _) => Err("an archived bot cannot be reactivated".into()),
        },
        Sleeping => match (state, paused) {
            (Sleeping, false) => Ok(Vec::new()),
            (Sleeping, true) => Ok(vec![BotVerb::Resume]),
            (Archived, _) => Err("an archived bot cannot be put to sleep".into()),
            _ => Err("the bot repository has no operation that puts a bot to sleep".into()),
        },
        Suspended => match (state, paused) {
            (Archived, _) => Err("an archived bot cannot be paused".into()),
            (_, true) => Ok(Vec::new()),
            (_, false) => Ok(vec![BotVerb::Pause]),
        },
        Archived => match state {
            Archived => Ok(Vec::new()),
            _ => Ok(vec![BotVerb::Archive]),
        },
    }
}

/// Whether a profile now carries what the target asked for. The paused flag is
/// the domain's expression of "suspended", so a target of `Suspended` is
/// reached by the flag alone.
pub fn transition_reached(target: BotState, bot: &BotProfile) -> bool {
    match target {
        BotState::Active => bot.state == BotState::Active && !bot.paused,
        BotState::Sleeping => bot.state == BotState::Sleeping && !bot.paused,
        BotState::Suspended => bot.paused,
        BotState::Archived => bot.state == BotState::Archived,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BotState::{Active, Archived, Sleeping, Suspended};

    /// Apply a plan to a simple model of the stored bot. A verb's precondition
    /// is asserted here, so a plan that asks for an impossible verb fails
    /// loudly instead of passing.
    fn apply(state: BotState, paused: bool, plan: &[BotVerb]) -> (BotState, bool) {
        let (mut state, mut paused) = (state, paused);
        for verb in plan {
            match verb {
                BotVerb::Resume => {
                    assert!(paused, "Resume is only emitted for a paused bot");
                    paused = false;
                }
                BotVerb::Wake => {
                    assert_eq!(state, Sleeping, "Wake is only valid from sleeping");
                    assert!(!paused, "Wake is refused for a paused bot");
                    state = Active;
                }
                BotVerb::Pause => {
                    assert_ne!(state, Archived, "Pause is refused for an archived bot");
                    paused = true;
                }
                BotVerb::Archive => state = Archived,
            }
        }
        (state, paused)
    }

    fn reaches(target: BotState, state: BotState, paused: bool) -> bool {
        match target {
            Active => state == Active && !paused,
            Sleeping => state == Sleeping && !paused,
            Suspended => paused,
            Archived => state == Archived,
        }
    }

    /// Every pair is explicit: an admitted plan really reaches its target, and
    /// a refusal happens only for a pair no stored operation can reach.
    #[test]
    fn every_state_pair_is_explicit_and_reaches_its_target() {
        let states = [Active, Sleeping, Suspended, Archived];
        for state in states {
            for paused in [false, true] {
                for target in states {
                    let plan = transition_plan(state, paused, target);
                    let unreachable = (state == Archived && target != Archived)
                        || (target == Active && state == Suspended)
                        || (target == Sleeping && state != Sleeping);
                    match plan {
                        Ok(verbs) => {
                            assert!(
                                !unreachable,
                                "admitted an unreachable {state:?} (paused {paused}) -> {target:?}: {verbs:?}"
                            );
                            let (next_state, next_paused) = apply(state, paused, &verbs);
                            assert!(
                                reaches(target, next_state, next_paused),
                                "{state:?} (paused {paused}) -> {target:?} via {verbs:?} ended at {next_state:?} (paused {next_paused})"
                            );
                        }
                        Err(reason) => assert!(
                            unreachable,
                            "refused a reachable {state:?} (paused {paused}) -> {target:?}: {reason}"
                        ),
                    }
                }
            }
        }
    }

    /// The recorded H2-1 confusion: the target chose the verb, so sleeping
    /// woke and activating merely resumed.
    #[test]
    fn the_target_state_chooses_the_verb_not_the_other_way_round() {
        assert_eq!(
            transition_plan(Sleeping, false, Active),
            Ok(vec![BotVerb::Wake]),
            "activating a sleeping bot wakes it"
        );
        assert!(
            transition_plan(Active, false, Sleeping).is_err(),
            "a running bot cannot be put to sleep, so the request must be refused"
        );
        assert_eq!(
            transition_plan(Active, true, Active),
            Ok(vec![BotVerb::Resume]),
            "activating a paused bot resumes it"
        );
        assert_eq!(
            transition_plan(Sleeping, true, Active),
            Ok(vec![BotVerb::Resume, BotVerb::Wake]),
            "a paused sleeping bot is resumed before it can be woken"
        );
    }

    #[test]
    fn a_reached_target_needs_no_verb() {
        let mut bot = BotProfile {
            state: Sleeping,
            ..BotProfile::default()
        };
        assert!(!transition_reached(Active, &bot));
        bot.state = Active;
        assert!(transition_reached(Active, &bot));
        assert!(!transition_reached(Suspended, &bot));
        bot.paused = true;
        assert!(transition_reached(Suspended, &bot));
        assert!(!transition_reached(Active, &bot));
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewBot {
    pub name: String,
    pub display_name: Option<String>,
    pub role: String,
    pub soul: Option<String>,
    pub model: Option<String>,
    pub department: Option<String>,
    pub capabilities: Vec<String>,
    pub toolsets: Vec<String>,
    pub skills: Vec<String>,
    pub budget: Option<phoenix_core::Budget>,
    pub max_concurrency: u32,
    pub metadata: Option<serde_json::Value>,
    pub actor: String,
}

impl NewBot {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a bot must have a name".into());
        }
        if self.role.trim().is_empty() {
            return Err("a bot must have a role".into());
        }
        if self.actor.trim().is_empty() {
            return Err("a bot must have an actor".into());
        }
        if let Some(budget) = self.budget.as_ref() {
            if budget.is_unlimited() {
                return Err("a bot budget must set at least one limit".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotEvent {
    pub id: String,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BotModelConfig {
    pub bot_name: String,
    pub model: String,
    pub provider: Option<String>,
    pub params: serde_json::Value,
}

impl BotModelConfig {
    pub fn is_empty(&self) -> bool {
        self.model.trim().is_empty() && self.params.is_null()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSummary {
    pub profile: BotProfile,
    pub model: Option<String>,
    pub model_source: String,
    pub memory_scope: String,
    pub dispatchable: bool,
}
