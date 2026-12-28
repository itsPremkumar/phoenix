use phoenix_tui::style::palette::{parse_hex, to_hex, Palette, Role, ALL_ROLES};
use phoenix_tui::style::theme_mode::{hsl_to_rgb, rgb_to_hsl};
use phoenix_tui::style::{analyze_harmony, HarmonyReport, Oklab};

const LIGHT_BG: (u8, u8, u8) = (255, 255, 255);

fn build(pairs: &[(Role, &str)]) -> Palette {
    let mut palette = Palette::default();
    for (role, hex) in pairs {
        palette.set(*role, parse_hex(hex).expect("valid hex"));
    }
    palette
}

fn flipped_defaults() -> Palette {
    let mut palette = Palette::default();
    for role in ALL_ROLES.iter().copied() {
        let (r, g, b) = role.default_rgb();
        let (h, s, l) = rgb_to_hsl(r, g, b);
        palette.set(role, hsl_to_rgb(h, s, 1.0 - l));
    }
    palette
}

fn hand_tuned() -> Palette {
    build(&[
        (Role::User, "#1467c2"),
        (Role::Ai, "#38853e"),
        (Role::Tool, "#6e7781"),
        (Role::FileLink, "#0256a9"),
        (Role::Dim, "#8c959f"),
        (Role::Accent, "#7444b4"),
        (Role::System, "#c2418f"),
        (Role::Queued, "#8a6404"),
        (Role::Asap, "#0e7d9e"),
        (Role::Pending, "#6e7781"),
        (Role::UserText, "#1f2328"),
        (Role::UserBg, "#eef2f8"),
        (Role::AiText, "#24292f"),
        (Role::HeaderIcon, "#0c758d"),
        (Role::HeaderName, "#2d496d"),
        (Role::HeaderSession, "#1f2328"),
        (Role::Success, "#38853e"),
        (Role::Warning, "#b67c0d"),
        (Role::Error, "#a91228"),
        (Role::Info, "#1577c8"),
        (Role::Border, "#8c959f"),
        (Role::SelectionBg, "#d7e3f4"),
    ])
}

fn report(name: &str, palette: &Palette) -> HarmonyReport {
    let report = analyze_harmony(palette, LIGHT_BG);
    println!(
        "== {name}: score {} ({}), scheme {}",
        report.score,
        report.grade(),
        report.scheme
    );
    for criterion in &report.criteria {
        println!(
            "   {:>20}: {:>3}{}",
            criterion.name,
            criterion.score,
            if criterion.critical { " *" } else { "" }
        );
    }
    for finding in report.top_findings(8) {
        println!("   - {finding}");
    }
    report
}

fn objective(palette: &Palette) -> (u8, u32) {
    let report = analyze_harmony(palette, LIGHT_BG);
    let detail: u32 = report
        .criteria
        .iter()
        .map(|criterion| criterion.score as u32)
        .sum();
    (report.score, detail)
}

const HUE_SLACK: f32 = 18.0;

fn tune(start: &Palette) -> Palette {
    let mut best = *start;
    let mut best_score = objective(&best);
    let steps = [0.06f32, 0.03, 0.015, 0.008];
    for &step in &steps {
        let mut improved = true;
        while improved {
            improved = false;
            for role in ALL_ROLES.iter().copied() {
                if matches!(role, Role::UserText | Role::AiText | Role::HeaderSession) {
                    continue;
                }
                let anchor = Oklab::from_rgb(start.rgb(role));
                let current = Oklab::from_rgb(best.rgb(role));
                let (l, c, h) = (
                    current.l,
                    current.chroma(),
                    current.hue_degrees().to_radians(),
                );
                let mut candidates = Vec::new();
                for (dl, dc, dh) in [
                    (step, 0.0, 0.0),
                    (-step, 0.0, 0.0),
                    (0.0, step * 0.5, 0.0),
                    (0.0, -step * 0.5, 0.0),
                    (0.0, 0.0, step * 60.0),
                    (0.0, 0.0, -step * 60.0),
                ] {
                    let nl = (l + dl).clamp(0.25, 0.97);
                    let nc = (c + dc).clamp(0.0, 0.22);
                    let nh = h + dh.to_radians();
                    let lab = Oklab {
                        l: nl,
                        a: nc * nh.cos(),
                        b: nc * nh.sin(),
                    };
                    if anchor.chroma() > 0.04 && lab.chroma() > 0.04 {
                        let delta = (lab.hue_degrees() - anchor.hue_degrees()).rem_euclid(360.0);
                        let delta = delta.min(360.0 - delta);
                        if delta > HUE_SLACK {
                            continue;
                        }
                    }
                    candidates.push(lab.to_rgb());
                }
                for rgb in candidates {
                    let mut trial = best;
                    trial.set(role, rgb);
                    let score = objective(&trial);
                    if score > best_score {
                        best = trial;
                        best_score = score;
                        improved = true;
                    }
                }
            }
        }
    }
    best
}

fn main() {
    let derived = flipped_defaults();
    let generated =
        phoenix_tui::style::harmony::generate_from_seed(Role::User.default_rgb(), LIGHT_BG);
    let tuned = tune(&hand_tuned());

    report("derived (runtime flip of dark defaults)", &derived);
    println!();
    report("generated (generate_from_seed, phoenix blue)", &generated);
    println!();
    report("hand-tuned start", &hand_tuned());
    println!();
    report("hand-tuned + metric descent", &tuned);

    println!("\nfinal palette hex values:");
    for role in ALL_ROLES.iter().copied() {
        println!("  {:>15}: {}", role.key(), to_hex(tuned.rgb(role)));
    }
}
