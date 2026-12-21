use crate::ai::{Model, ModelThinkingLevel};

pub const EXTENDED_THINKING_LEVELS: [ModelThinkingLevel; 7] = [
    ModelThinkingLevel::Off,
    ModelThinkingLevel::Minimal,
    ModelThinkingLevel::Low,
    ModelThinkingLevel::Medium,
    ModelThinkingLevel::High,
    ModelThinkingLevel::Xhigh,
    ModelThinkingLevel::Max,
];

pub const SUPPORTED_THINKING_LEVELS: [ModelThinkingLevel; 7] = EXTENDED_THINKING_LEVELS;

#[must_use]
pub fn thinking_level_index(level: ModelThinkingLevel) -> usize {
    // Every `ModelThinkingLevel` is listed in `EXTENDED_THINKING_LEVELS`; the
    // fallback is the first slot and is never taken.
    EXTENDED_THINKING_LEVELS
        .iter()
        .position(|candidate| *candidate == level)
        .unwrap_or(0)
}

#[must_use]
pub fn supports_thinking(model: &Model) -> bool {
    model.reasoning
        || model
            .thinking_level_map
            .as_ref()
            .is_some_and(|map| map.values().any(Option::is_some))
}

#[must_use]
pub fn get_supported_thinking_levels(model: &Model) -> Vec<ModelThinkingLevel> {
    if !supports_thinking(model) {
        return vec![ModelThinkingLevel::Off];
    }
    EXTENDED_THINKING_LEVELS
        .iter()
        .copied()
        .filter(|level| {
            let mapped = model
                .thinking_level_map
                .as_ref()
                .and_then(|map| map.get(level));
            match mapped {
                None => !matches!(level, ModelThinkingLevel::Xhigh | ModelThinkingLevel::Max),
                Some(None) => false,
                Some(Some(_)) => true,
            }
        })
        .collect()
}

#[must_use]
pub fn clamp_thinking_level(model: &Model, level: ModelThinkingLevel) -> ModelThinkingLevel {
    let available = get_supported_thinking_levels(model);
    if available.contains(&level) {
        return level;
    }
    let requested_index = thinking_level_index(level);
    for candidate in EXTENDED_THINKING_LEVELS.iter().skip(requested_index) {
        if available.contains(candidate) {
            return *candidate;
        }
    }
    for candidate in EXTENDED_THINKING_LEVELS
        .get(..requested_index)
        .unwrap_or_default()
        .iter()
        .rev()
    {
        if available.contains(candidate) {
            return *candidate;
        }
    }
    available
        .first()
        .copied()
        .unwrap_or(ModelThinkingLevel::Off)
}

#[must_use]
pub fn minimum_reasoning(model: &Model) -> Option<ModelThinkingLevel> {
    let minimum = clamp_thinking_level(model, ModelThinkingLevel::Off);
    (minimum != ModelThinkingLevel::Off).then_some(minimum)
}

#[must_use]
pub fn models_are_equal(a: Option<&Model>, b: Option<&Model>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.id == b.id && a.provider == b.provider,
        _ => false,
    }
}

#[must_use]
pub fn thinking_level_from_str(name: &str) -> Option<ModelThinkingLevel> {
    EXTENDED_THINKING_LEVELS
        .iter()
        .find(|level| level.wire_name() == name)
        .copied()
}

#[must_use]
pub fn thinking_level_map(
    pairs: &[(ModelThinkingLevel, Option<&str>)],
) -> std::collections::BTreeMap<ModelThinkingLevel, Option<String>> {
    pairs
        .iter()
        .map(|(key, value)| (*key, value.map(ToString::to_string)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{ModelCost, ModelInput, ThinkingLevelMap};
    use crate::JsNumber;

    fn model(reasoning: bool, map: Option<ThinkingLevelMap>) -> Model {
        Model {
            id: "m".into(),
            name: "m".into(),
            api: "openai-completions".into(),
            provider: "test".into(),
            base_url: "http://localhost".into(),
            reasoning,
            thinking_level_map: map,
            input: vec![ModelInput::Text],
            cost: ModelCost {
                input: JsNumber::from(0.0),
                output: JsNumber::from(0.0),
                cache_read: JsNumber::from(0.0),
                cache_write: JsNumber::from(0.0),
            },
            context_window: 128_000,
            max_tokens: 8_192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        }
    }

    #[test]
    fn clamps_thinking_levels() {
        let map = thinking_level_map(&[
            (ModelThinkingLevel::Off, Some("none")),
            (ModelThinkingLevel::Low, Some("low")),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high")),
        ]);
        let m = model(true, Some(map));
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::Off),
            ModelThinkingLevel::Off
        );
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::Minimal),
            ModelThinkingLevel::Minimal
        );
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::Medium),
            ModelThinkingLevel::High
        );
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::Xhigh),
            ModelThinkingLevel::High
        );
    }

    #[test]
    fn non_reasoning_models_only_support_off() {
        let m = model(false, None);
        assert_eq!(
            get_supported_thinking_levels(&m),
            vec![ModelThinkingLevel::Off]
        );
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::High),
            ModelThinkingLevel::Off
        );
    }

    #[test]
    fn an_addressable_map_enables_thinking_without_the_reasoning_flag() {
        let map = thinking_level_map(&[
            (ModelThinkingLevel::Off, None),
            (ModelThinkingLevel::Xhigh, Some("xhigh")),
        ]);
        let m = model(false, Some(map));
        assert_eq!(
            get_supported_thinking_levels(&m),
            vec![
                ModelThinkingLevel::Minimal,
                ModelThinkingLevel::Low,
                ModelThinkingLevel::Medium,
                ModelThinkingLevel::High,
                ModelThinkingLevel::Xhigh,
            ]
        );
        assert_eq!(
            clamp_thinking_level(&m, ModelThinkingLevel::Max),
            ModelThinkingLevel::Xhigh
        );
    }

    #[test]
    fn an_all_null_map_keeps_the_non_thinking_collapse() {
        let all_null = thinking_level_map(&[
            (ModelThinkingLevel::Off, None),
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, None),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, None),
            (ModelThinkingLevel::Xhigh, None),
            (ModelThinkingLevel::Max, None),
        ]);
        let non_thinking = model(false, Some(all_null.clone()));
        assert_eq!(
            get_supported_thinking_levels(&non_thinking),
            vec![ModelThinkingLevel::Off]
        );
        assert!(!supports_thinking(&non_thinking));
        let reasoning = model(true, Some(all_null));
        assert_eq!(get_supported_thinking_levels(&reasoning).len(), 0);
    }

    #[test]
    fn supports_thinking_reads_the_flag_and_the_map() {
        assert!(supports_thinking(&model(true, None)));
        assert!(!supports_thinking(&model(false, None)));
        let toggle = thinking_level_map(&[(ModelThinkingLevel::Off, Some("none"))]);
        assert!(supports_thinking(&model(false, Some(toggle))));
    }

    #[test]
    fn supported_levels_exclude_null_and_implicit_xhigh_max() {
        let map = thinking_level_map(&[
            (ModelThinkingLevel::Off, None),
            (ModelThinkingLevel::Low, Some("low")),
            (ModelThinkingLevel::High, Some("high")),
        ]);
        let m = model(true, Some(map));
        assert_eq!(
            get_supported_thinking_levels(&m),
            vec![
                ModelThinkingLevel::Minimal,
                ModelThinkingLevel::Low,
                ModelThinkingLevel::Medium,
                ModelThinkingLevel::High,
            ]
        );
    }

    #[test]
    fn wire_names_match_ts_keys() {
        assert_eq!(ModelThinkingLevel::Off.wire_name(), "off");
        assert_eq!(ModelThinkingLevel::Max.wire_name(), "max");
        assert_eq!(
            thinking_level_from_str("xhigh"),
            Some(ModelThinkingLevel::Xhigh)
        );
        assert_eq!(thinking_level_from_str("nope"), None);
    }

    #[test]
    fn wire_names_round_trip_the_whole_ladder() {
        for level in EXTENDED_THINKING_LEVELS {
            assert_eq!(thinking_level_from_str(level.wire_name()), Some(level));
        }
    }

    #[test]
    fn equality_is_provider_and_id() {
        let a = model(false, None);
        let mut b = a.clone();
        assert!(models_are_equal(Some(&a), Some(&b)));
        b.provider = "other".into();
        assert!(!models_are_equal(Some(&a), Some(&b)));
        assert!(!models_are_equal(Some(&a), None));
        assert!(!models_are_equal(None, None));
    }
}
