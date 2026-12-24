use super::{hue_delta, simulate_cvd, Oklab, CONTRAST_TARGET, DISTINCT_TARGET, MUST_DISTINGUISH};
use crate::style::palette::{Palette, Role};

const COLORFUL_L_MIN: f32 = 0.36;
const COLORFUL_L_MAX: f32 = 0.94;

pub fn generate_from_seed(seed: (u8, u8, u8), background: (u8, u8, u8)) -> Palette {
    let seed_lab = Oklab::from_rgb(seed);
    let bg = Oklab::from_rgb(background);
    let light_background = bg.l > 0.5;

    let chroma = seed_lab.chroma().clamp(0.06, 0.14);
    const NEUTRAL_SEED_CHROMA: f32 = 0.02;
    let hue = if seed_lab.chroma() < NEUTRAL_SEED_CHROMA {
        Oklab::from_rgb(Role::User.default_rgb()).hue_degrees()
    } else {
        seed_lab.hue_degrees()
    };

    let fg_l = if light_background {
        (bg.l - CONTRAST_TARGET - 0.10).max(0.08)
    } else {
        (bg.l + CONTRAST_TARGET + 0.16).min(0.92)
    };
    let dim_l = if light_background {
        (bg.l - CONTRAST_TARGET * 0.75).max(0.12)
    } else {
        (bg.l + CONTRAST_TARGET * 0.75).min(0.88)
    };
    let panel_l = if light_background {
        (bg.l - 0.06).max(0.0)
    } else {
        (bg.l + 0.06).min(1.0)
    };

    let away = if light_background { -1.0 } else { 1.0 };
    let band = if light_background { fg_l } else { 1.0 - fg_l };
    let step = |fraction: f32| {
        (fg_l + away * fraction * band * 0.85).clamp(COLORFUL_L_MIN, COLORFUL_L_MAX)
    };

    let wide = |fraction: f32| {
        let toward_bg_limit = if light_background {
            (bg.l - CONTRAST_TARGET * 0.8).max(COLORFUL_L_MIN)
        } else {
            (bg.l + CONTRAST_TARGET * 0.8).min(COLORFUL_L_MAX)
        };
        let extent = if fraction >= 0.0 {
            if light_background {
                fg_l
            } else {
                1.0 - fg_l
            }
        } else {
            (fg_l - toward_bg_limit).abs()
        };
        (fg_l + away * fraction * extent).clamp(COLORFUL_L_MIN, COLORFUL_L_MAX)
    };

    let neutral = |lightness: f32| -> (u8, u8, u8) {
        Oklab {
            l: lightness.clamp(COLORFUL_L_MIN, COLORFUL_L_MAX),
            a: 0.0,
            b: 0.0,
        }
        .to_rgb()
    };

    let at = |hue_offset: f32, lightness: f32, chroma_scale: f32| -> (u8, u8, u8) {
        let radians = (hue + hue_offset).to_radians();
        let chroma = chroma * chroma_scale;
        Oklab {
            l: lightness.clamp(COLORFUL_L_MIN, COLORFUL_L_MAX),
            a: chroma * radians.cos(),
            b: chroma * radians.sin(),
        }
        .to_rgb()
    };

    let mut palette = Palette::default();
    for (role, rgb) in [
        (Role::User, at(0.0, fg_l, 1.0)),
        (Role::Ai, at(180.0, step(0.35), 1.0)),
        (Role::Accent, at(270.0, wide(0.55), 1.2)),
        (Role::System, at(315.0, wide(-0.35), 1.0)),
        (Role::Info, at(45.0, wide(-0.5), 0.9)),
        (Role::FileLink, at(0.0, step(0.35), 0.7)),
        (Role::HeaderIcon, at(180.0, fg_l, 0.9)),
        (Role::HeaderName, at(0.0, fg_l, 0.22)),
        (Role::HeaderSession, at(0.0, step(0.75), 0.15)),
        (Role::Asap, at(180.0, wide(0.5), 0.9)),
        (Role::Queued, at(90.0, wide(-0.75), 1.2)),
        (Role::AiText, at(0.0, step(0.5), 0.12)),
        (Role::UserText, at(0.0, step(0.7), 0.1)),
        (Role::Tool, neutral(dim_l)),
        (Role::Pending, neutral(dim_l)),
        (Role::Dim, neutral(dim_l - 0.06)),
        (Role::Border, neutral(dim_l - 0.02)),
        (Role::UserBg, at(0.0, panel_l, 0.25)),
        (Role::SelectionBg, at(0.0, panel_l, 0.45)),
        (Role::Success, at_hue(145.0, wide(0.85), chroma * 0.85)),
        (Role::Warning, at_hue(80.0, wide(0.1), chroma * 1.3)),
        (Role::Error, at_hue(25.0, wide(-0.95), chroma * 1.35)),
    ] {
        palette.set(role, rgb);
    }

    separate_confusable_pairs(&mut palette, background, light_background);
    palette
}

fn separate_confusable_pairs(
    palette: &mut Palette,
    background: (u8, u8, u8),
    light_background: bool,
) {
    fn worst_distance(left: (u8, u8, u8), right: (u8, u8, u8)) -> f32 {
        let normal = Oklab::from_rgb(left).distance(Oklab::from_rgb(right));
        let deuter = Oklab::from_rgb(simulate_cvd(left, true))
            .distance(Oklab::from_rgb(simulate_cvd(right, true)));
        let protan = Oklab::from_rgb(simulate_cvd(left, false))
            .distance(Oklab::from_rgb(simulate_cvd(right, false)));
        normal.min(deuter).min(protan)
    }

    let bg_l = Oklab::from_rgb(background).l;
    let floor = CONTRAST_TARGET * 0.86;
    let (low, high) = if light_background {
        (COLORFUL_L_MIN, (bg_l - floor).max(COLORFUL_L_MIN + 0.02))
    } else {
        ((bg_l + floor).min(0.92), COLORFUL_L_MAX)
    };

    fn candidates(role: Role, lab: Oklab, low: f32, high: f32) -> Vec<Oklab> {
        const MIN_CHROMA: f32 = 0.05;

        let anchor = conventional_hue(role);
        let max_rotation = if matches!(role, Role::Success | Role::Warning | Role::Error) {
            45.0
        } else {
            180.0
        };
        let mut out = Vec::new();
        for delta in [0.04_f32, 0.08, 0.14, 0.22, 0.32] {
            out.push(Oklab {
                l: (lab.l + delta).min(high),
                ..lab
            });
            out.push(Oklab {
                l: (lab.l - delta).max(low),
                ..lab
            });
        }
        let chroma = lab.chroma().max(MIN_CHROMA);
        for rotation in (0..24)
            .map(|step| step as f32 * 15.0)
            .flat_map(|degrees| [degrees, -degrees])
            .filter(|degrees| {
                let resulting = lab.hue_degrees() + degrees;
                match anchor {
                    Some(anchor) => hue_delta(resulting, anchor) <= max_rotation,
                    None => degrees.abs() <= max_rotation,
                }
            })
        {
            let radians = (lab.hue_degrees() + rotation).to_radians();
            for scale in [0.7_f32, 1.0, 1.4] {
                let chroma = (chroma * scale).clamp(MIN_CHROMA, 0.20);
                for lightness in [
                    lab.l,
                    (lab.l + 0.12).clamp(low, high),
                    (lab.l - 0.12).clamp(low, high),
                ] {
                    out.push(Oklab {
                        l: lightness,
                        a: chroma * radians.cos(),
                        b: chroma * radians.sin(),
                    });
                }
            }
        }
        out.retain(|candidate| Oklab::from_rgb(candidate.to_rgb()).chroma() >= MIN_CHROMA * 0.9);
        out
    }

    fn weakest_pair(palette: &Palette) -> (f32, Option<(Role, Role)>) {
        let mut weakest = f32::MAX;
        let mut which = None;
        for (left, right) in MUST_DISTINGUISH.iter().copied() {
            let distance = worst_distance(palette.rgb(left), palette.rgb(right));
            if distance < weakest {
                weakest = distance;
                which = Some((left, right));
            }
        }
        (weakest, which)
    }

    for _ in 0..96 {
        let (current, weakest) = weakest_pair(palette);
        if current >= DISTINCT_TARGET {
            return;
        }
        let Some((left, right)) = weakest else {
            return;
        };

        let original = (palette.rgb(left), palette.rgb(right));
        let mut trial = *palette;
        let mut score_of = |a: Option<Oklab>, b: Option<Oklab>| -> f32 {
            if let Some(a) = a {
                trial.set(left, a.to_rgb());
            }
            if let Some(b) = b {
                trial.set(right, b.to_rgb());
            }
            let score = weakest_pair(&trial).0;
            trial.set(left, original.0);
            trial.set(right, original.1);
            score
        };

        let left_options = candidates(left, Oklab::from_rgb(original.0), low, high);
        let right_options = candidates(right, Oklab::from_rgb(original.1), low, high);
        let mut best: Option<(f32, Option<Oklab>, Option<Oklab>)> = None;
        let record = |score: f32,
                      a: Option<Oklab>,
                      b: Option<Oklab>,
                      best: &mut Option<(f32, Option<Oklab>, Option<Oklab>)>| {
            let improves = match best.as_ref() {
                Some((previous, _, _)) => score > *previous,
                None => true,
            };
            if score > current + 0.002 && improves {
                *best = Some((score, a, b));
            }
        };

        for candidate in &left_options {
            let score = score_of(Some(*candidate), None);
            record(score, Some(*candidate), None, &mut best);
        }
        for candidate in &right_options {
            let score = score_of(None, Some(*candidate));
            record(score, None, Some(*candidate), &mut best);
        }
        if best.is_none() {
            for a in &left_options {
                for b in &right_options {
                    let score = score_of(Some(*a), Some(*b));
                    record(score, Some(*a), Some(*b), &mut best);
                }
            }
        }

        match best {
            Some((_, a, b)) => {
                if let Some(a) = a {
                    palette.set(left, a.to_rgb());
                }
                if let Some(b) = b {
                    palette.set(right, b.to_rgb());
                }
            }
            None => return,
        }
    }
}

fn conventional_hue(role: Role) -> Option<f32> {
    match role {
        Role::Success => Some(145.0),
        Role::Warning => Some(80.0),
        Role::Error => Some(25.0),
        _ => None,
    }
}

fn at_hue(hue: f32, lightness: f32, chroma: f32) -> (u8, u8, u8) {
    let radians = hue.to_radians();
    Oklab {
        l: lightness.clamp(COLORFUL_L_MIN, COLORFUL_L_MAX),
        a: chroma * radians.cos(),
        b: chroma * radians.sin(),
    }
    .to_rgb()
}

#[cfg(test)]
mod generation {
    use super::*;
    use crate::style::harmony::{analyze, calibration};
    use crate::style::palette::ALL_ROLES;

    const DARK_BG: (u8, u8, u8) = (18, 18, 18);
    const LIGHT_BG: (u8, u8, u8) = (250, 250, 250);

    #[test]
    fn generated_palettes_score_well_from_any_seed() {
        let seeds = [
            (138, 180, 248),
            (255, 0, 0),
            (0, 255, 0),
            (10, 10, 10),
            (250, 250, 250),
            (128, 128, 128),
            (255, 0, 255),
        ];
        for background in [DARK_BG, LIGHT_BG] {
            for seed in seeds {
                let palette = generate_from_seed(seed, background);
                let report = analyze(&palette, background);
                assert!(
                    report.score >= 74,
                    "seed {seed:?} on bg {background:?} scored {} ({:?})",
                    report.score,
                    report.top_findings(3)
                );
            }
        }
    }

    #[test]
    fn generated_palettes_beat_hand_made_classics() {
        let best_hand_made = [
            calibration::solarized_dark(),
            calibration::gruvbox_dark(),
            calibration::dracula(),
            calibration::nord(),
        ]
        .iter()
        .map(|palette| analyze(palette, DARK_BG).score)
        .max()
        .expect("non-empty");

        let generated = analyze(&generate_from_seed((138, 180, 248), DARK_BG), DARK_BG).score;
        assert!(
            generated >= best_hand_made,
            "generated {generated} should at least match the best hand-made palette \
             ({best_hand_made})"
        );
    }

    #[test]
    fn separating_pairs_does_not_cost_readability() {
        for background in [DARK_BG, LIGHT_BG] {
            for seed in [(138, 180, 248), (255, 0, 0), (80, 250, 123)] {
                let report = analyze(&generate_from_seed(seed, background), background);
                let readability = report
                    .criteria
                    .iter()
                    .find(|criterion| criterion.name == "readability")
                    .expect("readability criterion");
                assert!(
                    readability.score >= 80,
                    "seed {seed:?} on {background:?} scored {} for readability ({:?})",
                    readability.score,
                    readability.findings
                );
            }
        }
    }

    #[test]
    fn generated_palettes_have_no_confusable_pairs() {
        for background in [DARK_BG, LIGHT_BG] {
            for seed in [
                (138, 180, 248),
                (255, 0, 0),
                (0, 255, 0),
                (128, 128, 128),
                (255, 0, 255),
                (10, 10, 10),
            ] {
                let palette = generate_from_seed(seed, background);
                for (left, right) in MUST_DISTINGUISH.iter().copied() {
                    for (label, simulate) in [
                        ("normal", None),
                        ("deuteranopia", Some(true)),
                        ("protanopia", Some(false)),
                    ] {
                        let project = |rgb: (u8, u8, u8)| match simulate {
                            Some(deuteranopia) => simulate_cvd(rgb, deuteranopia),
                            None => rgb,
                        };
                        let distance = Oklab::from_rgb(project(palette.rgb(left)))
                            .distance(Oklab::from_rgb(project(palette.rgb(right))));
                        assert!(
                            distance >= DISTINCT_TARGET * 0.7,
                            "seed {seed:?} on {background:?}: {} vs {} only {distance:.2} apart \
                             under {label}",
                            left.key(),
                            right.key()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn generated_palettes_are_reasonably_colorblind_safe() {
        for seed in [(138, 180, 248), (255, 0, 0), (0, 255, 0), (128, 128, 128)] {
            let report = analyze(&generate_from_seed(seed, DARK_BG), DARK_BG);
            let safety = report
                .criteria
                .iter()
                .find(|criterion| criterion.name == "colorblind safety")
                .expect("colorblind criterion");
            assert!(
                safety.score >= 55,
                "seed {seed:?} scored {} for colorblind safety ({:?})",
                safety.score,
                safety.findings
            );
        }
    }

    #[test]
    fn generated_palettes_beat_the_seed_used_naively_everywhere() {
        let seed = (138, 180, 248);
        let mut naive = Palette::default();
        for role in ALL_ROLES.iter().copied() {
            naive.set(role, seed);
        }
        let generated = analyze(&generate_from_seed(seed, DARK_BG), DARK_BG).score;
        let naive_score = analyze(&naive, DARK_BG).score;
        assert!(
            generated > naive_score + 20,
            "generated {generated} should clearly beat naive {naive_score}"
        );
    }

    #[test]
    fn generation_respects_the_background_it_targets() {
        let seed = (138, 180, 248);
        let for_dark = generate_from_seed(seed, DARK_BG);
        let for_light = generate_from_seed(seed, LIGHT_BG);
        let text_l = |palette: &Palette| Oklab::from_rgb(palette.rgb(Role::AiText)).l;
        assert!(
            text_l(&for_light) < text_l(&for_dark),
            "light-bg text {} should be darker than dark-bg text {}",
            text_l(&for_light),
            text_l(&for_dark)
        );
        assert!(
            analyze(&for_light, LIGHT_BG).score > analyze(&for_dark, LIGHT_BG).score,
            "the light-targeted palette should win on a light background"
        );
    }

    #[test]
    fn semantic_roles_keep_their_conventional_hues() {
        for background in [DARK_BG, LIGHT_BG] {
            for seed in [
                (138, 180, 248),
                (255, 0, 255),
                (0, 255, 0),
                (255, 0, 0),
                (128, 128, 128),
            ] {
                let palette = generate_from_seed(seed, background);
                for (role, expected_hue, label) in [
                    (Role::Success, 145.0, "green"),
                    (Role::Warning, 80.0, "amber"),
                    (Role::Error, 25.0, "red"),
                ] {
                    let rgb = palette.rgb(role);
                    let lab = Oklab::from_rgb(rgb);
                    assert!(
                        lab.chroma() >= 0.045,
                        "{} should still read as a color for seed {seed:?} on {background:?}, \
                         got {rgb:?} (chroma {:.3})",
                        role.key(),
                        lab.chroma()
                    );
                    let drift = hue_delta(lab.hue_degrees(), expected_hue);
                    assert!(
                        drift <= 50.0,
                        "{} should stay {label} for seed {seed:?} on {background:?}, got {rgb:?} \
                         ({drift:.0} degrees off)",
                        role.key()
                    );
                }
            }
        }
    }

    #[test]
    fn generation_is_deterministic() {
        let seed = (200, 120, 40);
        assert_eq!(
            generate_from_seed(seed, DARK_BG),
            generate_from_seed(seed, DARK_BG)
        );
    }
}
