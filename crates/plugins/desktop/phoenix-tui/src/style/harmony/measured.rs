use super::{Criterion, DISTINCT_TARGET, Oklab, as_percent, graph};
use crate::style::palette::{Palette, Role};

pub(super) fn visual_variety(palette: &Palette) -> Criterion {
    let topology = graph::default_topology();
    let concentration = graph::hue_concentration(palette, &topology);
    let chroma = graph::area_chroma(palette, &topology);

    const MONOTONE_CONCENTRATION: f32 = 0.85;
    const TINTED_CHROMA: f32 = 0.05;
    let washed = concentration > MONOTONE_CONCENTRATION
        && chroma > NEUTRAL_AREA_CHROMA
        && chroma < TINTED_CHROMA;

    let score = if washed {
        let excess = (concentration - MONOTONE_CONCENTRATION) / (1.0 - MONOTONE_CONCENTRATION);
        (1.0 - excess).clamp(0.0, 0.6)
    } else {
        1.0
    };

    let mut findings = Vec::new();
    if washed {
        let mut dominant: Vec<(Role, f32, f32)> = topology
            .nodes
            .iter()
            .filter_map(|node| {
                let lab = Oklab::from_rgb(palette.rgb(node.role));
                (lab.chroma() >= 0.02).then_some((
                    node.role,
                    topology.area_fraction(node.role),
                    lab.hue_degrees(),
                ))
            })
            .collect();
        dominant.sort_by(|left, right| right.1.total_cmp(&left.1));
        let listed: Vec<String> = dominant
            .iter()
            .take(3)
            .map(|(role, share, hue)| {
                format!(
                    "{} ({:.0}% of screen, hue {hue:.0})",
                    role.key(),
                    share * 100.0
                )
            })
            .collect();
        findings.push(format!(
            "the screen is dominated by one desaturated hue, so it reads as a drab wash \
             (area chroma {chroma:.2}): {}. Either push these toward neutral gray or give \
             them real saturation.",
            listed.join(", ")
        ));
    }

    Criterion {
        name: "visual variety",
        score: as_percent(score),
        weight: 2.0,
        findings,
        critical: true,
    }
}

const NEUTRAL_AREA_CHROMA: f32 = 0.015;

pub(super) fn neighbour_separation(palette: &Palette) -> Criterion {
    let topology = graph::default_topology();
    let (mean, worst) = graph::adjacent_separation(palette, &topology);
    let score = (mean / DISTINCT_TARGET).clamp(0.0, 1.0);

    let mut findings = Vec::new();
    if let Some((left, right, distance)) = worst
        && distance < DISTINCT_TARGET * 0.75
    {
        findings.push(format!(
            "{} and {} are rendered next to each other but only {distance:.2} apart",
            left.key(),
            right.key()
        ));
    }

    Criterion {
        name: "neighbour contrast",
        score: as_percent(score),
        weight: 1.5,
        findings,
        critical: false,
    }
}
