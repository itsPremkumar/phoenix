//! Deterministic admission gate for the superagent
//! (plan §5.A A1+A2 — "the gate is code, the judgement is the model").
//!
//! Whether work may *start* is decided by code, never by a model. [`admit`]
//! maps an incoming trigger to an admission strength:
//!
//! * [`Admission::Explicit`] — an allowed sender addressed the agent, a
//!   follow-up on a live thread, or an admission-table cell configured
//!   `explicit`. May auto-accept under `auto` mode.
//! * [`Admission::Inferred`] — a candidate for assessment (A3); never
//!   auto-accepts outside `auto`.
//! * [`Admission::NotAdmitted`] — refused with a stable [`GateCode`].
//!
//! Rules (plan §5.A, ported from dsh and generalized to Phoenix sources):
//!
//! 1. Bots can only ever produce `Inferred`, and only when the message is
//!    visible to the scope (addressed, or the scope observes all messages).
//!    They never produce `Explicit` and never take the follow-up path.
//! 2. A sender on the allowed list who addresses the agent (mention / direct
//!    message) is `Explicit` in every accept mode.
//! 3. Everyone else consults the source's 3-cell admission table keyed by
//!    `(listed?, addressed?)`; unaddressed cells only apply when the scope
//!    observes all messages (otherwise the message is never seen: `NoMention`).
//! 4. Follow-up override: a human message on a thread with live tickets gets
//!    follow-up strength (explicit if listed, else inferred) — conversations
//!    continue without re-mentioning. A human-priority lane note: bots and CI
//!    never take this path.
//!
//! Accept-mode (`off | observe | auto`) gating happens later, in the Eval layer
//! (A5) — the gate's verdicts do not depend on it. Everything is additionally
//! gated behind [`GateInput::source_enabled`]: a disabled source admits nothing.
//!
//! Matched policy rules are determined by the assessment layer (A3), not by the
//! gate: [`Admission::Inferred`] is emitted with an empty rule list that the
//! Eval records fill in.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The source-local identity of the actor behind a trigger.
///
/// Identities are never mapped across sources: the same human on GitHub and on
/// chat are two different actors (plan A4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActorRef<'a> {
    /// Stable source-local identifier (e.g. a GitHub login, a chat user id).
    pub id: &'a str,
    /// Display name as presented by the source, when available.
    pub display_name: Option<&'a str>,
}

impl<'a> ActorRef<'a> {
    /// An actor known only by its source-local id.
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            display_name: None,
        }
    }
}

/// How the incoming message addressed the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Addressing {
    /// The agent was @-mentioned in the message.
    Mention,
    /// The message was sent directly to the agent (DM / assigned).
    Direct,
    /// The message did not address the agent at all.
    None,
}

/// One row of the 3-cell admission table: the `(listed?, addressed?)` class a
/// message falls into when rules 2 and 4 do not decide it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionRow {
    /// A listed sender whose message did not address the agent.
    ListedUnaddressed,
    /// An unlisted sender who addressed the agent.
    UnlistedAddressed,
    /// An unlisted sender whose message did not address the agent.
    UnlistedUnaddressed,
}

/// Why a trigger was admitted, recorded on the mandate and every decision.
///
/// One canonical definition, shared with the mandate model (`crate::mandate`
/// re-exports this type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// An allowed sender addressed the agent directly (mention / direct).
    #[default]
    Addressed,
    /// A human follow-up on a thread with live tickets (no re-mention needed).
    FollowUp,
    /// Granted by a specific 3-cell admission-table row.
    Admission {
        /// The `(listed?, addressed?)` row that granted the admission.
        row: AdmissionRow,
    },
    /// A bot's event. Never produces [`Admission::Explicit`] and never
    /// auto-accepts; bots can only propose candidates for assessment.
    Bot,
}

/// A single cell of the 3-cell admission table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    /// This class of message is admitted explicitly (may auto-accept).
    Explicit,
    /// This class of message is a candidate for assessment only.
    Inferred,
    /// This class of message is ignored without assessment.
    Ignore,
}

/// The source's 3-cell admission table keyed by `(listed?, addressed?)`
/// (plan §5.A A2). The listed+addressed class is not a cell: an allowed sender
/// who addresses the agent is always `Explicit` (rule 2).
///
/// Plan defaults: `listed_unaddressed = inferred`, `unlisted_addressed =
/// ignore`, `unlisted_unaddressed = ignore`. Setting `unlisted_addressed =
/// explicit` turns a support channel into "anyone may request by mentioning".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct AdmissionCells {
    /// Cell for listed senders who did not address the agent.
    pub listed_unaddressed: Cell,
    /// Cell for unlisted senders who addressed the agent.
    pub unlisted_addressed: Cell,
    /// Cell for unlisted senders who did not address the agent.
    pub unlisted_unaddressed: Cell,
}

impl Default for AdmissionCells {
    fn default() -> Self {
        Self {
            listed_unaddressed: Cell::Inferred,
            unlisted_addressed: Cell::Ignore,
            unlisted_unaddressed: Cell::Ignore,
        }
    }
}

/// Stable machine-readable refusal codes for [`Admission::NotAdmitted`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GateCode {
    /// The actor is a bot and its message is not a candidate at all
    /// (unaddressed in a scope that does not observe all messages).
    #[default]
    NotHuman,
    /// The sender is not on the allowed list and the matching cell says ignore.
    NotAMember,
    /// A listed sender's message class is configured as ignored.
    AdmissionIgnored,
    /// The message did not address the agent and the scope does not observe
    /// all messages, so the message never reaches the agent.
    NoMention,
    /// The source is disabled; nothing is admitted while it is off.
    SourceOff,
}

impl GateCode {
    /// Stable snake_case label for records, logs, and the panel.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotHuman => "not_human",
            Self::NotAMember => "not_a_member",
            Self::AdmissionIgnored => "admission_ignored",
            Self::NoMention => "no_mention",
            Self::SourceOff => "source_off",
        }
    }
}

impl fmt::Display for GateCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The gate's verdict for one incoming trigger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Admission {
    /// Admitted explicitly: an allowed sender addressed the agent, a human
    /// follow-up on a live thread, or an `explicit` admission cell.
    Explicit {
        /// Why the trigger was admitted.
        basis: Basis,
    },
    /// A candidate for assessment (A3). Never auto-accepts outside `auto`.
    Inferred {
        /// Why the trigger is a candidate.
        basis: Basis,
        /// Matched policy rules; filled by the assessment layer (A3), the gate
        /// itself emits an empty list.
        rules: Vec<String>,
    },
    /// Refused; the trigger is recorded with its [`GateCode`] only.
    NotAdmitted {
        /// Stable refusal reason.
        code: GateCode,
    },
}

impl Admission {
    /// Whether this verdict is [`Admission::Explicit`].
    pub fn is_explicit(&self) -> bool {
        matches!(self, Self::Explicit { .. })
    }

    /// Whether this verdict is [`Admission::Inferred`].
    pub fn is_inferred(&self) -> bool {
        matches!(self, Self::Inferred { .. })
    }

    /// The admission basis, for any admitted verdict (`Explicit`/`Inferred`).
    pub fn basis(&self) -> Option<Basis> {
        match self {
            Self::Explicit { basis } | Self::Inferred { basis, .. } => Some(*basis),
            Self::NotAdmitted { .. } => None,
        }
    }
}

/// Everything the gate needs to know about one incoming trigger.
///
/// A borrowed view over the source snapshot and the trigger: cheap to build per
/// trigger, never serialized (durable records store the resulting
/// [`Admission`] and [`Basis`] instead).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateInput<'a> {
    /// The source-local identity behind the trigger.
    pub actor: ActorRef<'a>,
    /// Whether the actor is a bot per the source's bot list.
    pub actor_is_bot: bool,
    /// How the message addressed the agent.
    pub addressed: Addressing,
    /// Whether the actor is on the source's allowed list. For bots this mirrors
    /// the source's bot list; the bot path only needs visibility, not listing.
    pub listed: bool,
    /// Whether the source scope observes all messages (chat-style scopes do;
    /// issue-style scopes only see addressed messages).
    pub scope_observes_all: bool,
    /// Whether the thread already has live tickets — enables the follow-up
    /// override (rule 4) for human senders.
    pub thread_has_live_tickets: bool,
    /// The source's 3-cell admission table.
    pub cells: AdmissionCells,
    /// Whether `auto` accept mode is active anywhere. Recorded for decision
    /// auditing; the gate's verdict deliberately does not depend on it —
    /// accept-mode gating happens in the Eval layer (A5).
    pub accept_mode_active: bool,
    /// Whether the source is enabled. A disabled source admits nothing.
    pub source_enabled: bool,
}

/// Decide the admission strength for one trigger, deterministically.
///
/// First match wins, in this order:
///
/// 1. **Source off** → [`GateCode::SourceOff`] (everything is gated behind the
///    source being enabled).
/// 2. **Bots** (rule 1) → `Inferred { basis: Bot }` if the message is visible
///    (addressed, or the scope observes all messages); otherwise
///    [`GateCode::NotHuman`]. Bots never reach `Explicit` and never take the
///    follow-up path, regardless of cells or live tickets.
/// 3. **Follow-up override** (rule 4, humans only) → `Explicit` for listed
///    senders; otherwise `Inferred`, unless the sender's own cell is
///    `Explicit`, which upgrades an unlisted sender to `Explicit`. The
///    subscription fan-out (B2) delivers follow-ups on threads with live
///    tickets even when the scope does not observe all messages, so this rule
///    applies without the addressing/visibility check.
/// 4. **Listed + addressed** (rule 2) → `Explicit { basis: Addressed }` in
///    every accept mode.
/// 5. **Visibility**: unaddressed messages in a scope that does not observe
///    all messages are never seen → [`GateCode::NoMention`].
/// 6. **The 3-cell table** (rule 3): the cell for `(listed?, addressed?)`
///    decides; `Ignore` maps to [`GateCode::AdmissionIgnored`] for listed
///    senders (they are members, this message class is ignored) and
///    [`GateCode::NotAMember`] for unlisted senders.
pub fn admit(input: &GateInput) -> Admission {
    // 1. A disabled source admits nothing, whatever else is true.
    if !input.source_enabled {
        return Admission::NotAdmitted {
            code: GateCode::SourceOff,
        };
    }

    let addressed = matches!(input.addressed, Addressing::Mention | Addressing::Direct);

    // 2. Bots: only ever inferred, only when the message is visible to the
    //    scope; never follow-up, never explicit, cells do not apply.
    if input.actor_is_bot {
        return if addressed || input.scope_observes_all {
            Admission::Inferred {
                basis: Basis::Bot,
                rules: Vec::new(),
            }
        } else {
            Admission::NotAdmitted {
                code: GateCode::NotHuman,
            }
        };
    }

    // 3. Follow-up override (humans only): conversations on threads with live
    //    tickets continue without re-mentioning. Listed senders are explicit;
    //    unlisted senders are inferred unless their own cell upgrades them.
    if input.thread_has_live_tickets {
        if input.listed {
            return Admission::Explicit {
                basis: Basis::FollowUp,
            };
        }
        let upgraded = match input.addressed {
            Addressing::Mention | Addressing::Direct => {
                input.cells.unlisted_addressed == Cell::Explicit
            }
            Addressing::None => input.cells.unlisted_unaddressed == Cell::Explicit,
        };
        return if upgraded {
            Admission::Explicit {
                basis: Basis::FollowUp,
            }
        } else {
            Admission::Inferred {
                basis: Basis::FollowUp,
                rules: Vec::new(),
            }
        };
    }

    // 4. A listed sender who addressed the agent is explicit in every mode.
    if input.listed && addressed {
        return Admission::Explicit {
            basis: Basis::Addressed,
        };
    }

    // 5. Unaddressed messages are invisible to a scope that does not observe
    //    all messages.
    if !addressed && !input.scope_observes_all {
        return Admission::NotAdmitted {
            code: GateCode::NoMention,
        };
    }

    // 6. Everyone else consults the 3-cell admission table.
    let (row, cell) = if input.listed {
        (
            AdmissionRow::ListedUnaddressed,
            input.cells.listed_unaddressed,
        )
    } else if addressed {
        (
            AdmissionRow::UnlistedAddressed,
            input.cells.unlisted_addressed,
        )
    } else {
        (
            AdmissionRow::UnlistedUnaddressed,
            input.cells.unlisted_unaddressed,
        )
    };
    match cell {
        Cell::Explicit => Admission::Explicit {
            basis: Basis::Admission { row },
        },
        Cell::Inferred => Admission::Inferred {
            basis: Basis::Admission { row },
            rules: Vec::new(),
        },
        Cell::Ignore => Admission::NotAdmitted {
            code: if input.listed {
                GateCode::AdmissionIgnored
            } else {
                GateCode::NotAMember
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build an admission table with the given cells.
    fn cells(
        listed_unaddressed: Cell,
        unlisted_addressed: Cell,
        unlisted_unaddressed: Cell,
    ) -> AdmissionCells {
        AdmissionCells {
            listed_unaddressed,
            unlisted_addressed,
            unlisted_unaddressed,
        }
    }

    /// Build a gate input; `accept_mode_active` and `source_enabled` default on.
    fn input(
        listed: bool,
        addressed: Addressing,
        bot: bool,
        observes_all: bool,
        live: bool,
        cells: AdmissionCells,
    ) -> GateInput<'static> {
        GateInput {
            actor: ActorRef {
                id: "actor-1",
                display_name: Some("Actor One"),
            },
            actor_is_bot: bot,
            addressed,
            listed,
            scope_observes_all: observes_all,
            thread_has_live_tickets: live,
            cells,
            accept_mode_active: true,
            source_enabled: true,
        }
    }

    /// Pinned outcomes for the full `(source × bot × listed × addressed ×
    /// observes_all × live × cell)` matrix. One entry per distinct rule path,
    /// including every ordering interaction between rules 1–6.
    #[test]
    fn gate_matrix_is_pinned() {
        let def = AdmissionCells::default();
        let all_ignore = cells(Cell::Ignore, Cell::Ignore, Cell::Ignore);
        let all_explicit = cells(Cell::Explicit, Cell::Explicit, Cell::Explicit);
        let support_channel = cells(Cell::Inferred, Cell::Explicit, Cell::Inferred);
        let inferred = |basis| Admission::Inferred {
            basis,
            rules: Vec::new(),
        };
        let explicit = |basis| Admission::Explicit { basis };
        let refused = |code| Admission::NotAdmitted { code };

        let cases: Vec<(&str, GateInput<'static>, Admission)> =
            vec![
            // --- 1. source_enabled gates everything -------------------------
            (
                "source_off_refuses_a_listed_sender_mention",
                GateInput {
                    source_enabled: false,
                    ..input(true, Addressing::Mention, false, false, false, all_explicit)
                },
                refused(GateCode::SourceOff),
            ),
            (
                "source_off_refuses_a_bot_even_when_addressed",
                GateInput {
                    source_enabled: false,
                    ..input(true, Addressing::Mention, true, true, false, all_explicit)
                },
                refused(GateCode::SourceOff),
            ),
            (
                "source_off_wins_over_follow_up_and_cells",
                GateInput {
                    source_enabled: false,
                    ..input(false, Addressing::None, false, true, true, all_explicit)
                },
                refused(GateCode::SourceOff),
            ),
            // --- 2. bots ----------------------------------------------------
            (
                "bot_mention_is_inferred_with_bot_basis",
                input(true, Addressing::Mention, true, false, false, def),
                inferred(Basis::Bot),
            ),
            (
                "bot_direct_is_inferred_with_bot_basis",
                input(true, Addressing::Direct, true, false, false, def),
                inferred(Basis::Bot),
            ),
            (
                "bot_unaddressed_in_observing_scope_is_inferred",
                input(false, Addressing::None, true, true, false, def),
                inferred(Basis::Bot),
            ),
            (
                "bot_unaddressed_in_narrow_scope_is_not_human",
                input(false, Addressing::None, true, false, false, def),
                refused(GateCode::NotHuman),
            ),
            (
                "bot_verdict_ignores_cells_entirely",
                input(true, Addressing::Mention, true, false, false, all_ignore),
                inferred(Basis::Bot),
            ),
            (
                "bot_never_takes_the_follow_up_path",
                input(false, Addressing::None, true, true, true, def),
                inferred(Basis::Bot),
            ),
            // --- 3. follow-up override (humans only) ------------------------
            (
                "follow_up_listed_is_explicit_even_unaddressed_in_narrow_scope",
                input(true, Addressing::None, false, false, true, def),
                explicit(Basis::FollowUp),
            ),
            (
                "follow_up_listed_mention_is_explicit",
                input(true, Addressing::Mention, false, false, true, def),
                explicit(Basis::FollowUp),
            ),
            (
                "follow_up_listed_beats_an_ignore_cell",
                input(true, Addressing::None, false, true, true, all_ignore),
                explicit(Basis::FollowUp),
            ),
            (
                "follow_up_unlisted_defaults_to_inferred",
                input(false, Addressing::Mention, false, false, true, def),
                inferred(Basis::FollowUp),
            ),
            (
                "follow_up_unlisted_unaddressed_defaults_to_inferred",
                input(false, Addressing::None, false, true, true, def),
                inferred(Basis::FollowUp),
            ),
            (
                "follow_up_unlisted_unaddressed_in_narrow_scope_still_granted",
                input(false, Addressing::None, false, false, true, def),
                inferred(Basis::FollowUp),
            ),
            (
                "follow_up_unlisted_cell_upgrades_to_explicit",
                input(false, Addressing::Mention, false, false, true, support_channel),
                explicit(Basis::FollowUp),
            ),
            (
                "follow_up_ignore_cell_does_not_downgrade_to_refusal",
                input(false, Addressing::None, false, true, true, all_ignore),
                inferred(Basis::FollowUp),
            ),
            // --- 4. listed + addressed --------------------------------------
            (
                "listed_mention_is_explicit_in_every_configuration",
                input(true, Addressing::Mention, false, false, false, all_ignore),
                explicit(Basis::Addressed),
            ),
            (
                "listed_direct_is_explicit",
                input(true, Addressing::Direct, false, false, false, def),
                explicit(Basis::Addressed),
            ),
            // --- 5. visibility ----------------------------------------------
            (
                "listed_unaddressed_in_narrow_scope_is_no_mention",
                input(true, Addressing::None, false, false, false, def),
                refused(GateCode::NoMention),
            ),
            (
                "unlisted_unaddressed_in_narrow_scope_is_no_mention",
                input(false, Addressing::None, false, false, false, def),
                refused(GateCode::NoMention),
            ),
            // --- 6. the 3-cell table ----------------------------------------
            (
                "listed_unaddressed_default_cell_is_inferred",
                input(true, Addressing::None, false, true, false, def),
                inferred(Basis::Admission {
                    row: AdmissionRow::ListedUnaddressed,
                }),
            ),
            (
                "listed_unaddressed_ignore_cell_is_admission_ignored",
                input(true, Addressing::None, false, true, false, all_ignore),
                refused(GateCode::AdmissionIgnored),
            ),
            (
                "listed_unaddressed_explicit_cell_is_explicit",
                input(true, Addressing::None, false, true, false, all_explicit),
                explicit(Basis::Admission {
                    row: AdmissionRow::ListedUnaddressed,
                }),
            ),
            (
                "unlisted_addressed_default_cell_is_not_a_member",
                input(false, Addressing::Mention, false, false, false, def),
                refused(GateCode::NotAMember),
            ),
            (
                "unlisted_addressed_inferred_cell_is_inferred",
                // The point of this case is the unlisted+addressed cell being
                // `Inferred` — none of the shared fixtures has that cell set
                // (the default table leaves it `Ignore`,
                // `support_channel` upgrades it to `Explicit`), so pin it
                // with dedicated cells where ONLY this cell is Inferred.
                input(
                    false,
                    Addressing::Direct,
                    false,
                    false,
                    false,
                    cells(Cell::Ignore, Cell::Inferred, Cell::Ignore),
                ),
                inferred(Basis::Admission {
                    row: AdmissionRow::UnlistedAddressed,
                }),
            ),
            (
                "unlisted_addressed_explicit_cell_turns_a_support_channel_into_anyone_may_request",
                input(false, Addressing::Mention, false, false, false, support_channel),
                explicit(Basis::Admission {
                    row: AdmissionRow::UnlistedAddressed,
                }),
            ),
            (
                "unlisted_unaddressed_default_cell_is_not_a_member",
                input(false, Addressing::None, false, true, false, def),
                refused(GateCode::NotAMember),
            ),
            (
                "unlisted_unaddressed_inferred_cell_is_inferred",
                input(false, Addressing::None, false, true, false, support_channel),
                inferred(Basis::Admission {
                    row: AdmissionRow::UnlistedUnaddressed,
                }),
            ),
            (
                "unlisted_unaddressed_explicit_cell_is_explicit",
                input(false, Addressing::None, false, true, false, all_explicit),
                explicit(Basis::Admission {
                    row: AdmissionRow::UnlistedUnaddressed,
                }),
            ),
        ];

        assert!(
            cases.len() >= 24,
            "the pinned matrix must stay comprehensive"
        );
        for (name, input, expected) in cases {
            assert_eq!(admit(&input), expected, "case `{name}` diverged");
        }
    }

    /// Plan acceptance property: no bot path yields `Explicit`, whatever the
    /// cells, addressing, scope, or live tickets say.
    #[test]
    fn no_bot_path_yields_explicit() {
        let tables = [
            AdmissionCells::default(),
            cells(Cell::Explicit, Cell::Explicit, Cell::Explicit),
            cells(Cell::Ignore, Cell::Ignore, Cell::Ignore),
        ];
        for addressed in [Addressing::Mention, Addressing::Direct, Addressing::None] {
            for observes_all in [true, false] {
                for listed in [true, false] {
                    for live in [true, false] {
                        for &table in &tables {
                            let input = input(listed, addressed, true, observes_all, live, table);
                            assert!(
                                !admit(&input).is_explicit(),
                                "bot must never be explicit: {input:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Accept-mode gating happens later (A5): flipping `accept_mode_active`
    /// must not change any gate verdict.
    #[test]
    fn accept_mode_does_not_change_the_gate() {
        for input in [
            input(
                true,
                Addressing::Mention,
                false,
                false,
                false,
                AdmissionCells::default(),
            ),
            input(
                false,
                Addressing::Mention,
                false,
                true,
                false,
                AdmissionCells::default(),
            ),
            input(
                false,
                Addressing::None,
                true,
                false,
                false,
                AdmissionCells::default(),
            ),
        ] {
            let with_auto = admit(&input);
            let without = admit(&GateInput {
                accept_mode_active: false,
                ..input
            });
            assert_eq!(
                with_auto, without,
                "the gate must not depend on accept mode"
            );
        }
    }

    /// The plan's default table: inferred / ignore / ignore.
    #[test]
    fn default_cells_match_the_plan() {
        let cells = AdmissionCells::default();
        assert_eq!(cells.listed_unaddressed, Cell::Inferred);
        assert_eq!(cells.unlisted_addressed, Cell::Ignore);
        assert_eq!(cells.unlisted_unaddressed, Cell::Ignore);
    }

    /// Default cells survive a serde roundtrip of a stored source config.
    #[test]
    fn admission_cells_roundtrip_with_defaults() {
        let json = serde_json::json!({ "unlisted_addressed": "explicit" });
        let cells: AdmissionCells = serde_json::from_value(json).expect("partial config");
        assert_eq!(cells.listed_unaddressed, Cell::Inferred, "plan default");
        assert_eq!(cells.unlisted_addressed, Cell::Explicit);
        assert_eq!(cells.unlisted_unaddressed, Cell::Ignore, "plan default");
        let full = serde_json::to_value(AdmissionCells::default()).unwrap();
        let back: AdmissionCells = serde_json::from_value(full).unwrap();
        assert_eq!(back, AdmissionCells::default());
    }

    /// Gate codes render as their stable snake_case labels.
    #[test]
    fn gate_codes_display_as_snake_case_labels() {
        assert_eq!(GateCode::NotHuman.to_string(), "not_human");
        assert_eq!(GateCode::NotAMember.to_string(), "not_a_member");
        assert_eq!(GateCode::AdmissionIgnored.to_string(), "admission_ignored");
        assert_eq!(GateCode::NoMention.to_string(), "no_mention");
        assert_eq!(GateCode::SourceOff.to_string(), "source_off");
        for code in [
            GateCode::NotHuman,
            GateCode::NotAMember,
            GateCode::AdmissionIgnored,
            GateCode::NoMention,
            GateCode::SourceOff,
        ] {
            assert_eq!(code.as_str(), code.to_string());
            let back: GateCode =
                serde_json::from_value(serde_json::json!(code.to_string())).unwrap();
            assert_eq!(back, code);
        }
    }
}
