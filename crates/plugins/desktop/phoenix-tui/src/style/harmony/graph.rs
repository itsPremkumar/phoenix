use crate::style::harmony::Oklab;
use crate::style::palette::{Palette, Role, ALL_ROLES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeWeight {
    pub role: Role,
    pub cells: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub left: Role,
    pub right: Role,
    pub touches: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Topology {
    pub nodes: Vec<NodeWeight>,
    pub edges: Vec<Edge>,
}

impl Topology {
    pub fn total_cells(&self) -> u32 {
        self.nodes.iter().map(|node| node.cells).sum()
    }

    pub fn area_fraction(&self, role: Role) -> f32 {
        let total = self.total_cells();
        if total == 0 {
            return 0.0;
        }
        self.nodes
            .iter()
            .find(|node| node.role == role)
            .map_or(0.0, |node| node.cells as f32 / total as f32)
    }

    pub fn from_counts(
        nodes: impl IntoIterator<Item = (Role, u32)>,
        edges: impl IntoIterator<Item = (Role, Role, u32)>,
    ) -> Self {
        Self {
            nodes: nodes
                .into_iter()
                .map(|(role, cells)| NodeWeight { role, cells })
                .collect(),
            edges: edges
                .into_iter()
                .map(|(left, right, touches)| Edge {
                    left,
                    right,
                    touches,
                })
                .collect(),
        }
    }

    pub fn uniform() -> Self {
        Self {
            nodes: ALL_ROLES
                .iter()
                .copied()
                .map(|role| NodeWeight { role, cells: 1 })
                .collect(),
            edges: Vec::new(),
        }
    }
}

pub fn default_topology() -> Topology {
    Topology::from_counts(
        [
            (Role::Dim, 1004),
            (Role::HeaderName, 137),
            (Role::System, 63),
            (Role::UserText, 42),
            (Role::Pending, 41),
            (Role::User, 9),
            (Role::Error, 3),
            (Role::Warning, 1),
        ],
        [
            (Role::Dim, Role::HeaderName, 10),
            (Role::Error, Role::User, 3),
            (Role::HeaderName, Role::UserText, 3),
            (Role::Pending, Role::User, 2),
            (Role::User, Role::Warning, 1),
        ],
    )
}

pub fn hue_concentration(palette: &Palette, topology: &Topology) -> f32 {
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut weight = 0.0f32;
    for node in &topology.nodes {
        let lab = Oklab::from_rgb(palette.rgb(node.role));
        if lab.chroma() < NEUTRAL_CHROMA {
            continue;
        }
        let radians = lab.hue_degrees().to_radians();
        let w = node.cells as f32;
        x += radians.cos() * w;
        y += radians.sin() * w;
        weight += w;
    }
    if weight <= 0.0 {
        return 0.0;
    }
    ((x * x + y * y).sqrt() / weight).clamp(0.0, 1.0)
}

const NEUTRAL_CHROMA: f32 = 0.04;

pub fn area_chroma(palette: &Palette, topology: &Topology) -> f32 {
    let mut chroma = 0.0f32;
    let mut weight = 0.0f32;
    for node in &topology.nodes {
        chroma += Oklab::from_rgb(palette.rgb(node.role)).chroma() * node.cells as f32;
        weight += node.cells as f32;
    }
    if weight <= 0.0 {
        0.0
    } else {
        chroma / weight
    }
}

pub fn adjacent_separation(
    palette: &Palette,
    topology: &Topology,
) -> (f32, Option<(Role, Role, f32)>) {
    let mut total = 0.0f32;
    let mut weight = 0.0f32;
    let mut worst: Option<(Role, Role, f32)> = None;
    for edge in &topology.edges {
        if edge.left == edge.right {
            continue;
        }
        let distance = Oklab::from_rgb(palette.rgb(edge.left))
            .distance(Oklab::from_rgb(palette.rgb(edge.right)));
        let w = edge.touches as f32;
        total += distance * w;
        weight += w;
        if worst.is_none_or(|(_, _, previous)| distance < previous) {
            worst = Some((edge.left, edge.right, distance));
        }
    }
    if weight <= 0.0 {
        return (1.0, None);
    }
    (total / weight, worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_role_topology(left: Role, right: Role) -> Topology {
        Topology::from_counts([(left, 10), (right, 10)], [(left, right, 5)])
    }

    #[test]
    fn uniform_topology_has_no_edges_and_equal_weights() {
        let topology = Topology::uniform();
        assert_eq!(topology.nodes.len(), ALL_ROLES.len());
        assert!(topology.edges.is_empty());
        let share = topology.area_fraction(Role::User);
        assert!((share - 1.0 / ALL_ROLES.len() as f32).abs() < 1e-6);
    }

    #[test]
    fn area_fraction_reflects_measured_cells() {
        let topology = Topology::from_counts([(Role::User, 30), (Role::Ai, 10)], []);
        assert!((topology.area_fraction(Role::User) - 0.75).abs() < 1e-6);
        assert!((topology.area_fraction(Role::Ai) - 0.25).abs() < 1e-6);
        assert_eq!(topology.area_fraction(Role::Error), 0.0);
    }

    #[test]
    fn hue_concentration_sees_area_weighted_collapse() {
        let mut palette = Palette::default();
        palette.set(Role::User, (110, 120, 40));
        palette.set(Role::Ai, (120, 130, 45));
        palette.set(Role::Warning, (115, 125, 42));
        palette.set(Role::Error, (60, 90, 220));

        let collapsed = Topology::from_counts(
            [
                (Role::User, 30),
                (Role::Ai, 30),
                (Role::Warning, 30),
                (Role::Error, 1),
            ],
            [],
        );
        let spread = Topology::from_counts(
            [
                (Role::User, 1),
                (Role::Ai, 1),
                (Role::Warning, 1),
                (Role::Error, 90),
            ],
            [],
        );

        let collapsed_score = hue_concentration(&palette, &collapsed);
        assert!(
            collapsed_score > 0.9,
            "three same-hue roles covering the screen should read as monotone, got {collapsed_score:.2}"
        );

        let spread_score = hue_concentration(&palette, &spread);
        assert!(
            spread_score > 0.9,
            "one dominant hue is still monotone, got {spread_score:.2}"
        );

        let mixed = Topology::from_counts(
            [
                (Role::User, 25),
                (Role::Ai, 25),
                (Role::Warning, 25),
                (Role::Error, 75),
            ],
            [],
        );
        let mixed_score = hue_concentration(&palette, &mixed);
        assert!(
            mixed_score < collapsed_score,
            "mixing a second hue into real area must lower concentration \
             ({mixed_score:.2} vs {collapsed_score:.2})"
        );
    }

    #[test]
    fn hue_concentration_ignores_neutrals() {
        let mut palette = Palette::default();
        palette.set(Role::User, (200, 60, 60));
        palette.set(Role::Dim, (128, 128, 128));
        let topology = Topology::from_counts([(Role::User, 5), (Role::Dim, 500)], []);
        assert!(hue_concentration(&palette, &topology) > 0.95);
    }

    #[test]
    fn adjacent_separation_flags_touching_lookalikes() {
        let mut palette = Palette::default();
        palette.set(Role::User, (100, 140, 200));
        palette.set(Role::Ai, (104, 143, 203));
        let (mean, worst) = adjacent_separation(&palette, &two_role_topology(Role::User, Role::Ai));
        assert!(mean < 0.05, "near-identical neighbours should score low");
        let (left, right, distance) = worst.expect("a worst edge exists");
        assert_eq!((left, right), (Role::User, Role::Ai));
        assert!(distance < 0.05);
    }

    #[test]
    fn adjacent_separation_is_neutral_without_measured_edges() {
        let palette = Palette::default();
        let (mean, worst) = adjacent_separation(&palette, &Topology::uniform());
        assert_eq!(mean, 1.0);
        assert!(worst.is_none());
    }

    #[test]
    fn adjacent_separation_weights_frequent_contacts_more() {
        let mut palette = Palette::default();
        palette.set(Role::User, (100, 140, 200));
        palette.set(Role::Ai, (104, 143, 203));
        palette.set(Role::Success, (60, 200, 90));
        palette.set(Role::Error, (220, 70, 70));

        let rare_clash = Topology::from_counts(
            [
                (Role::User, 1),
                (Role::Ai, 1),
                (Role::Success, 1),
                (Role::Error, 1),
            ],
            [(Role::User, Role::Ai, 1), (Role::Success, Role::Error, 100)],
        );
        let common_clash = Topology::from_counts(
            [
                (Role::User, 1),
                (Role::Ai, 1),
                (Role::Success, 1),
                (Role::Error, 1),
            ],
            [(Role::User, Role::Ai, 100), (Role::Success, Role::Error, 1)],
        );

        let (rare, _) = adjacent_separation(&palette, &rare_clash);
        let (common, _) = adjacent_separation(&palette, &common_clash);
        assert!(
            common < rare,
            "a clash that happens constantly should score worse than a rare one \
             ({common:.3} vs {rare:.3})"
        );
    }
}
