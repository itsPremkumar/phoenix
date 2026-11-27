//! DL-05 honesty envelope, mirroring the shared
//! `phoenix-memory-brain::epistemics::CallerConfidence` pattern.
//!
//! A number that was never measured or observed must never be presented as a
//! measured score. Such a value is either unknown (`value: None`) or carried
//! with an explicit `basis` that discloses it as a heuristic. There is no
//! neutral `0.5`/`0.8` that quietly stands in for missing evidence.

/// Basis labels. These deliberately match the labels already used elsewhere in
/// the workspace (`caller_omitted`, `caller_supplied`, `unmeasured`) so clients
/// can treat them uniformly.
pub mod basis {
    pub const UNMEASURED: &str = "unmeasured";
    pub const HEURISTIC: &str = "heuristic_unmeasured";
    pub const CALLER_SUPPLIED: &str = "caller_supplied";
    pub const STORED_RECORD: &str = "stored_record_value";

    /// Serde default for legacy records that predate the `*_basis` column.
    /// An old record never gets to claim it was measured.
    pub fn unmeasured() -> String {
        UNMEASURED.to_string()
    }
}

/// A confidence value paired with the basis that justifies it. Mirrors
/// `CallerConfidence` from `phoenix-memory-brain`; the cognition crate does not
/// depend on that crate, so the pattern is reproduced locally.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ScoredConfidence {
    pub value: Option<f64>,
    pub basis: &'static str,
}

impl ScoredConfidence {
    /// Use for a caller-supplied number. An omitted or non-finite value stays
    /// `None` with an explicit basis; it is never replaced by a neutral score.
    pub fn from_option(value: Option<f64>) -> Self {
        match value.filter(|value| value.is_finite()) {
            Some(value) => Self {
                value: Some(value.clamp(0.0, 1.0)),
                basis: basis::CALLER_SUPPLIED,
            },
            None => Self::unmeasured(),
        }
    }

    /// Unknown confidence: no evidence was supplied, so there is no number.
    pub fn unmeasured() -> Self {
        Self {
            value: None,
            basis: basis::UNMEASURED,
        }
    }

    /// A ranking-only heuristic. The number is explicitly labelled as not
    /// measured; it is never evidence that the claim is true.
    pub fn heuristic(value: f64) -> Self {
        Self {
            value: Some(value.clamp(0.0, 1.0)),
            basis: basis::HEURISTIC,
        }
    }
}

/// Numeric fallbacks for legacy fields/columns that cannot be made nullable
/// within this crate. These are *not* evidence and must always travel beside
/// an explicit basis; they exist only so old schemas keep a finite number.
pub mod legacy_value {
    /// User-stated preference placeholder in `MemoryPreferenceRow`.
    pub const PREFERENCE: f64 = 0.8;
    /// Internal belief fallback in `BeliefRow` when the caller omits a value.
    pub const BELIEF: f64 = 0.6;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_omitted_confidence_is_null_with_an_explicit_basis() {
        let honest = ScoredConfidence::from_option(None);
        assert_eq!(honest.value, None);
        assert_eq!(honest.basis, basis::UNMEASURED);
        assert_eq!(
            serde_json::to_value(honest).unwrap()["basis"],
            serde_json::json!(basis::UNMEASURED)
        );
    }

    #[test]
    fn a_non_finite_confidence_is_not_promoted_to_a_number() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let honest = ScoredConfidence::from_option(Some(bad));
            assert_eq!(honest.value, None);
            assert_eq!(honest.basis, basis::UNMEASURED);
        }
    }

    #[test]
    fn a_supplied_confidence_is_preserved_and_labelled() {
        let honest = ScoredConfidence::from_option(Some(0.73));
        assert_eq!(honest.value, Some(0.73));
        assert_eq!(honest.basis, basis::CALLER_SUPPLIED);
        let clamped = ScoredConfidence::from_option(Some(4.2));
        assert_eq!(clamped.value, Some(1.0));
    }

    #[test]
    fn a_heuristic_is_labelled_as_unmeasured_not_as_evidence() {
        let heuristic = ScoredConfidence::heuristic(0.5);
        assert_eq!(heuristic.value, Some(0.5));
        assert_eq!(heuristic.basis, basis::HEURISTIC);
        assert_ne!(heuristic.basis, "measured");
    }
}
