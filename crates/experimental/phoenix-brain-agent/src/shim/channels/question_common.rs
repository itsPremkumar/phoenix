//! Option-list validation shared by the interactive-question tools.
//!
//! Contract: trim every entry, drop empties, enforce the distinct-count
//! bounds, and refuse duplicates case-sensitively (the buttons are
//! rendered verbatim, so `Yes` and `yes` are different buttons).

/// Why an option list was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionsError {
    /// Fewer valid options than `min` (carries the valid count).
    TooFew { count: usize, min: usize },
    /// More valid options than the cap (carries the count).
    TooMany(usize),
    /// The same option appears twice (carries the duplicate).
    Duplicate(String),
}

/// Trim, drop empties, and enforce `min..=max` distinct options.
pub fn check_options(raw: Vec<String>, min: usize, max: usize) -> Result<Vec<String>, OptionsError> {
    let options: Vec<String> = raw
        .into_iter()
        .map(|option| option.trim().to_string())
        .filter(|option| !option.is_empty())
        .collect();
    let count = options.len();
    if count < min {
        return Err(OptionsError::TooFew { count, min });
    }
    if count > max {
        return Err(OptionsError::TooMany(count));
    }
    for index in 0..options.len() {
        let later = options[index + 1..]
            .iter()
            .find(|other| **other == options[index]);
        if let Some(duplicate) = later {
            return Err(OptionsError::Duplicate(duplicate.clone()));
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_drops_and_enforces_bounds() {
        let options = check_options(
            vec!["  a ".into(), "".into(), "b".into()],
            1,
            4,
        )
        .expect("valid");
        assert_eq!(options, vec!["a", "b"]);
        assert!(matches!(
            check_options(vec![], 1, 4),
            Err(OptionsError::TooFew { count: 0, min: 1 })
        ));
        assert!(matches!(
            check_options(vec!["a".into(), "a".into()], 1, 4),
            Err(OptionsError::Duplicate(_))
        ));
    }
}
