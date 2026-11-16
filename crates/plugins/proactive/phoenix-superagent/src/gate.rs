use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActorRef<'a> {
    pub id: &'a str,
    pub display_name: Option<&'a str>,
}

impl<'a> ActorRef<'a> {
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            display_name: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Addressing {
    Mention,
    Direct,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdmissionRow {
    ListedUnaddressed,
    UnlistedAddressed,
    UnlistedUnaddressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    #[default]
    Addressed,
    FollowUp,
    Admission {
        row: AdmissionRow,
    },
    Bot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    Explicit,
    Inferred,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct AdmissionCells {
    pub listed_unaddressed: Cell,
    pub unlisted_addressed: Cell,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GateCode {
    #[default]
    NotHuman,
    NotAMember,
    AdmissionIgnored,
    NoMention,
    SourceOff,
}

impl GateCode {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Admission {
    Explicit {
        basis: Basis,
    },
    Inferred {
        basis: Basis,
        rules: Vec<String>,
    },
    NotAdmitted {
        code: GateCode,
    },
}

impl Admission {
    pub fn is_explicit(&self) -> bool {
        matches!(self, Self::Explicit { .. })
    }

    pub fn is_inferred(&self) -> bool {
        matches!(self, Self::Inferred { .. })
    }

    pub fn basis(&self) -> Option<Basis> {
        match self {
            Self::Explicit { basis } | Self::Inferred { basis, .. } => Some(*basis),
            Self::NotAdmitted { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateInput<'a> {
    pub actor: ActorRef<'a>,
    pub actor_is_bot: bool,
    pub addressed: Addressing,
    pub listed: bool,
    pub scope_observes_all: bool,
    pub thread_has_live_tickets: bool,
    pub cells: AdmissionCells,
    pub accept_mode_active: bool,
    pub source_enabled: bool,
}

pub fn admit(input: &GateInput) -> Admission {
    if !input.source_enabled {
        return Admission::NotAdmitted {
            code: GateCode::SourceOff,
        };
    }

    let addressed = matches!(input.addressed, Addressing::Mention | Addressing::Direct);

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

    if input.listed && addressed {
        return Admission::Explicit {
            basis: Basis::Addressed,
        };
    }

    if !addressed && !input.scope_observes_all {
        return Admission::NotAdmitted {
            code: GateCode::NoMention,
        };
    }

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

    #[test]
    fn default_cells_match_the_plan() {
        let cells = AdmissionCells::default();
        assert_eq!(cells.listed_unaddressed, Cell::Inferred);
        assert_eq!(cells.unlisted_addressed, Cell::Ignore);
        assert_eq!(cells.unlisted_unaddressed, Cell::Ignore);
    }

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
