//! Specification Generator for Phoenix Rust code.
//!
//! Automatically generates candidate preconditions, postconditions, and loop
//! invariants for critical functions identified by the verification engine.
//! LLM suggestions are validated against actual tool output never trusted
//! autonomously.

use phoenix_verification_engine::{CriticalityReason, SpecificationCategory};

/// Auto-generated specification for a critical function.
///
/// These are candidate specifications that must be validated by actual
/// verification tools. LLMs may suggest specifications, but must never be
/// trusted to declare proof successful without tool validation.
#[derive(Debug, Clone)]
pub struct AutoSpecification {
    /// The function path this specification applies to
    pub path: String,
    /// Generated precondition (may be None if not applicable)
    pub precondition: Option<String>,
    /// Generated postcondition (may be None if not applicable)
    pub postcondition: Option<String>,
    /// Generated loop invariants
    pub loop_invariants: Vec<String>,
    /// Category of specification
    pub category: SpecificationCategory,
    /// Confidence score in this generation (0.0 to 1.0)
    ///
    /// **This is not a correctness guarantee**. Only actual verifier exit
    /// status validates the specification.
    pub confidence: f64,
    /// Heuristic flags indicating what kind of generation was performed
    pub generation_flags: SpecificationFlags,
}

/// Flags indicating how the specification was generated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecificationFlags {
    /// Generated from pattern recognition in source code
    PatternBased,
    /// Generated from type inference
    TypeInferred,
    /// Generated from documentation comments
    DocCommentDerived,
    /// Generated from comparative analysis with similar functions
    Comparative,
    /// Generated with low confidence - needs manual review
    NeedsManualReview,
    /// Generated with high confidence from clear patterns
    HighConfidence,
}

/// Generate candidate specifications for a critical function based on its
/// criticality reason and the source code context.
///
/// # Important
///
/// These are *candidate* specifications only. They must be validated by
/// actual verification tools (Kani, Creusot, Verus, etc.). The LLM must not
/// declare these as proven without tool validation.
pub fn generate_for_critical_function(
    function_path: &str,
    source: &str,
    criticality: &CriticalityReason,
) -> Option<AutoSpecification> {
    let category = match criticality {
        CriticalityReason::Arithmetic => SpecificationCategory::Arithmetic,
        CriticalityReason::Unsafe => SpecificationCategory::Safety,
        CriticalityReason::Ffi => SpecificationCategory::Ffi,
        CriticalityReason::Concurrency => SpecificationCategory::Concurrency,
        CriticalityReason::Invariant => SpecificationCategory::Safety,
        CriticalityReason::Model => SpecificationCategory::BusinessLogic,
        CriticalityReason::Performance => SpecificationCategory::BusinessLogic,
        CriticalityReason::Security => SpecificationCategory::BusinessLogic,
        CriticalityReason::Configuration => SpecificationCategory::BusinessLogic,
        CriticalityReason::Other(_) => {
            SpecificationCategory::Other("critical function".to_string())
        }
    };

    let candidate = match criticality {
        CriticalityReason::Arithmetic => arithmetic_specification(source),
        CriticalityReason::Unsafe => unsafe_specification(source),
        CriticalityReason::Ffi => pattern_specification(source, &FFI_SPEC_TEMPLATE),
        CriticalityReason::Concurrency => pattern_specification(source, &CONCURRENCY_SPEC_TEMPLATE),
        CriticalityReason::Invariant => pattern_specification(source, &INVARIANT_SPEC_TEMPLATE),
        CriticalityReason::Model => pattern_specification(source, &MODEL_SPEC_TEMPLATE),
        CriticalityReason::Performance => pattern_specification(source, &PERFORMANCE_SPEC_TEMPLATE),
        CriticalityReason::Security => pattern_specification(source, &SECURITY_SPEC_TEMPLATE),
        CriticalityReason::Configuration | CriticalityReason::Other(_) => SpecCandidate {
            precondition: None,
            postcondition: None,
            loop_invariants: Vec::new(),
            flags: SpecificationFlags::NeedsManualReview,
            confidence: 0.3,
        },
    };

    Some(AutoSpecification {
        path: function_path.to_string(),
        precondition: candidate.precondition,
        postcondition: candidate.postcondition,
        loop_invariants: candidate.loop_invariants,
        category,
        confidence: candidate.confidence,
        generation_flags: candidate.flags,
    })
}

struct SpecCandidate {
    precondition: Option<String>,
    postcondition: Option<String>,
    loop_invariants: Vec<String>,
    flags: SpecificationFlags,
    confidence: f64,
}

struct PatternRule {
    needles: &'static [&'static str],
    invariants: &'static [&'static str],
    override_meta: Option<(SpecificationFlags, f64)>,
}

struct SpecTemplate {
    default_flags: SpecificationFlags,
    default_confidence: f64,
    precondition: &'static str,
    postcondition: &'static str,
    rules: &'static [PatternRule],
}

const FFI_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::Comparative,
    default_confidence: 0.5,
    precondition: "/* Precondition: OS/C FFI arguments are valid */",
    postcondition: "/* Postcondition: FFI call completed without corruption */",
    rules: &[
        PatternRule {
            needles: &["c_str", "c_char", "c_types"],
            invariants: &[
                "/* FFI invariant: C string is null-terminated */",
                "/* FFI invariant: C function does not mutate Phoenix state */",
            ],
            override_meta: Some((SpecificationFlags::HighConfidence, 0.8)),
        },
        PatternRule {
            needles: &["os_str", "os_string"],
            invariants: &["/* OS string invariant: valid OS encoding */"],
            override_meta: None,
        },
    ],
};

const CONCURRENCY_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::PatternBased,
    default_confidence: 0.5,
    precondition: "/* Precondition: proper synchronization primitives are initialized */",
    postcondition: "/* Postcondition: locks are released, state is consistent */",
    rules: &[
        PatternRule {
            needles: &["Mutex", "mutex"],
            invariants: &[
                "/* Concurrency invariant: mutex is held exclusively when accessed */",
                "/* Concurrency invariant: mutex is released on all exit paths */",
            ],
            override_meta: Some((SpecificationFlags::NeedsManualReview, 0.6)),
        },
        PatternRule {
            needles: &["atomic", "Atomic"],
            invariants: &["/* Concurrency invariant: atomic operation is linearizable */"],
            override_meta: Some((SpecificationFlags::HighConfidence, 0.75)),
        },
        PatternRule {
            needles: &["RwLock", "rwlock"],
            invariants: &["/* Concurrency invariant: RwLock write lock is exclusive */"],
            override_meta: None,
        },
    ],
};

const INVARIANT_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::PatternBased,
    default_confidence: 0.5,
    precondition: "/* Precondition: invariant holds on entry */",
    postcondition: "/* Postcondition: invariant holds on exit */",
    rules: &[
        PatternRule {
            needles: &["invariant", "Invariant"],
            invariants: &["/* Documented invariant: see code comments */"],
            override_meta: Some((SpecificationFlags::PatternBased, 0.7)),
        },
        PatternRule {
            needles: &["assert"],
            invariants: &["/* Assertion-backed invariant */"],
            override_meta: None,
        },
    ],
};

const MODEL_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::PatternBased,
    default_confidence: 0.4,
    precondition: "/* Precondition: model inputs are valid */",
    postcondition: "/* Postcondition: model output is consistent with input */",
    rules: &[
        PatternRule {
            needles: &["model", "Model"],
            invariants: &["/* Model invariant: input preprocessing is deterministic */"],
            override_meta: None,
        },
        PatternRule {
            needles: &["prompt", "Prompt"],
            invariants: &["/* Model invariant: prompt handling is side-effect free */"],
            override_meta: None,
        },
    ],
};

const PERFORMANCE_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::PatternBased,
    default_confidence: 0.4,
    precondition: "/* Precondition: inputs are within expected performance bounds */",
    postcondition: "/* Postcondition: execution time within expected bounds */",
    rules: &[PatternRule {
        needles: &["loop", "Loop"],
        invariants: &["/* Performance invariant: loop termination is guaranteed */"],
        override_meta: None,
    }],
};

const SECURITY_SPEC_TEMPLATE: SpecTemplate = SpecTemplate {
    default_flags: SpecificationFlags::PatternBased,
    default_confidence: 0.5,
    precondition: "/* Precondition: security checks are performed */",
    postcondition: "/* Postcondition: no security violations detected */",
    rules: &[
        PatternRule {
            needles: &["sanitize", "Sanitize"],
            invariants: &["/* Security invariant: input is validated/sanitized */"],
            override_meta: None,
        },
        PatternRule {
            needles: &["validate", "Validate"],
            invariants: &["/* Security invariant: input validation is performed */"],
            override_meta: None,
        },
    ],
};

/// Generate specification candidates from a declarative pattern template.
fn pattern_specification(source: &str, template: &SpecTemplate) -> SpecCandidate {
    let mut invariants = Vec::new();
    let mut flags = template.default_flags.clone();
    let mut confidence = template.default_confidence;

    for rule in template.rules {
        if rule.needles.iter().any(|needle| source.contains(needle)) {
            invariants.extend(rule.invariants.iter().map(|inv| (*inv).to_string()));
            if let Some((rule_flags, rule_confidence)) = &rule.override_meta {
                flags = rule_flags.clone();
                confidence = *rule_confidence;
            }
        }
    }

    let (precondition, postcondition) = if invariants.is_empty() {
        (None, None)
    } else {
        (
            Some(template.precondition.to_string()),
            Some(template.postcondition.to_string()),
        )
    };

    SpecCandidate {
        precondition,
        postcondition,
        loop_invariants: invariants,
        flags,
        confidence,
    }
}

/// Generate arithmetic specification candidates.
fn arithmetic_specification(source: &str) -> SpecCandidate {
    let mut invariants = Vec::new();
    let mut flags = SpecificationFlags::PatternBased;
    let mut confidence = 0.7;

    // Check for wrapping arithmetic patterns
    let has_wrapping = source.contains("wrapping");
    let has_unchecked = source.contains("unchecked");
    let has_checked = source.contains("checked");

    // Try to detect function parameters that look like numeric operations
    let has_explicit_params = source.contains("fn ") && source.contains("->");

    if has_explicit_params && (has_wrapping || has_unchecked || !has_checked) {
        let precondition =
            Some("/* Precondition: inputs must not cause arithmetic overflow */\n".to_string());
        let postcondition = Some(
            "/* Postcondition: result is mathematically correct or wraps definedly */\n"
                .to_string(),
        );

        // Generate loop invariants if loops are present
        if source.contains("for ") || source.contains("while ") {
            invariants.push("/* Loop invariant: accumulator tracks partial sum */".to_string());
            flags = SpecificationFlags::HighConfidence;
            confidence = 0.85;
        }

        SpecCandidate {
            precondition,
            postcondition,
            loop_invariants: invariants,
            flags,
            confidence,
        }
    } else if has_explicit_params {
        // Normal function without explicit wrapping - still generate candidates
        SpecCandidate {
            precondition: Some("/* Precondition: inputs are valid numeric values */".to_string()),
            postcondition: Some(
                "/* Postcondition: result is consistent with inputs */".to_string(),
            ),
            loop_invariants: invariants,
            flags: SpecificationFlags::PatternBased,
            confidence: 0.5,
        }
    } else {
        SpecCandidate {
            precondition: None,
            postcondition: None,
            loop_invariants: invariants,
            flags,
            confidence,
        }
    }
}

/// Generate unsafe code specification candidates.
fn unsafe_specification(source: &str) -> SpecCandidate {
    let mut invariants = Vec::new();
    let mut flags = SpecificationFlags::PatternBased;
    let mut confidence = 0.6;

    // Check for raw pointer operations
    let has_raw_ptr = source.contains("*mut") || source.contains("*const");

    // Check for FFI calls
    let has_ffi = source.contains("extern ") || source.contains("C function");

    // Check for unsafe fn
    let is_unsafe_fn = source.lines().any(|l| l.trim().starts_with("unsafe fn"));

    if is_unsafe_fn {
        invariants.push(
            "/* Unsafe fn invariant: all preconditions established before entry */".to_string(),
        );
        invariants
            .push("/* Unsafe fn invariant: all postconditions maintained on exit */".to_string());
    }

    if has_raw_ptr {
        invariants
            .push("/* Raw pointer invariant: pointer is valid for reads/writes */".to_string());
        flags = SpecificationFlags::NeedsManualReview;
        confidence = 0.4; // Raw pointers are hard to verify automatically
    }

    if has_ffi && !is_unsafe_fn {
        invariants.push("/* FFI invariant: foreign function respects its contract */".to_string());
    }

    let (precondition, postcondition) = if is_unsafe_fn || has_raw_ptr || has_ffi {
        (
            Some("/* Precondition: all safety invariants established */".to_string()),
            Some("/* Postcondition: all safety invariants restored */".to_string()),
        )
    } else {
        (None, None)
    };

    SpecCandidate {
        precondition,
        postcondition,
        loop_invariants: invariants,
        flags,
        confidence,
    }
}

/// Extract the function source from a larger source file.
///
/// Finds the function at the given line number and returns its body.
pub fn extract_function_source(source: &str, function_line: usize) -> Option<String> {
    let lines: Vec<&str> = source.lines().collect();
    if function_line == 0 || function_line > lines.len() {
        return None;
    }

    let start_line = function_line - 1; // 0-indexed
    let mut end_line = start_line;

    // Find the end of the function by looking for the next function or end of file
    for (i, &next_line) in lines.iter().enumerate().skip(start_line + 1) {
        // Check if this line starts a new function
        if next_line.trim().starts_with("fn ") || next_line.trim().starts_with("pub fn ") {
            end_line = i - 1;
            break;
        }
        // Check for closing brace of the function
        if next_line.trim() == "}" && i > start_line {
            // Count braces to determine if we've closed the function
            // Simple heuristic: if we've seen an opening brace at start_line
            // and now see a matching close, we're done
            end_line = i;
            break;
        }
    }

    // If we didn't find a closing boundary, go to end of file
    if end_line < start_line {
        end_line = lines.len() - 1;
    }

    let func_source: String = lines[start_line..=end_line].join("\n");
    Some(func_source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arithmetic_specification_with_wrapping() {
        let source = r#"fn add(a: i32, b: i32) -> i32 {
    a wrapping_add b
}"#;
        let spec = generate_for_critical_function("fn add", source, &CriticalityReason::Arithmetic);
        assert!(spec.is_some());
        let spec = spec.unwrap();
        assert_eq!(spec.category, SpecificationCategory::Arithmetic);
        // Should have precondition and postcondition due to wrapping
        assert!(spec.precondition.is_some());
        assert!(spec.postcondition.is_some());
    }

    #[test]
    fn test_unsafe_specification() {
        let source = r#"unsafe fn raw_pointer_deref(ptr: *const i32) -> i32 {
    *ptr
}"#;
        let spec = generate_for_critical_function(
            "fn raw_pointer_deref",
            source,
            &CriticalityReason::Unsafe,
        );
        assert!(spec.is_some());
        let spec = spec.unwrap();
        assert_eq!(spec.category, SpecificationCategory::Safety);
        // Should have some invariants for raw pointers
        assert!(!spec.loop_invariants.is_empty());
    }

    #[test]
    fn test_ffi_specification() {
        let source = r#"extern "C" fn c_puts(s: *const i8) -> i32 {
    // C FFI call
}"#;
        let spec = generate_for_critical_function("fn c_puts", source, &CriticalityReason::Ffi);
        assert!(spec.is_some());
        let spec = spec.unwrap();
        assert_eq!(spec.category, SpecificationCategory::Ffi);
    }

    #[test]
    fn test_concurrency_specification() {
        let source = r#"fn use_mutex(mutex: &mut std::sync::Mutex<i32>) {
    let _guard = mutex.lock().unwrap();
    *mutex.get_mut().unwrap() = 42;
}"#;
        let spec =
            generate_for_critical_function("fn use_mutex", source, &CriticalityReason::Concurrency);
        assert!(spec.is_some());
        let spec = spec.unwrap();
        assert_eq!(spec.category, SpecificationCategory::Concurrency);
        // Should have concurrency invariants
        assert!(!spec.loop_invariants.is_empty());
    }

    #[test]
    fn test_extract_function_source() {
        let source = r#"fn outer() {
    fn inner() {
        // inner function
    }
    outer_operation()
}"#;
        let extracted = extract_function_source(source, 2); // inner function starts at line 2
        assert!(extracted.is_some());
        let extracted = extracted.unwrap();
        assert!(extracted.contains("fn inner"));
    }

    #[test]
    fn test_specification_flags() {
        let source = r#"fn add(a: i32, b: i32) -> i32 {
    a wrapping_add b
}"#;
        let spec = generate_for_critical_function("fn add", source, &CriticalityReason::Arithmetic);
        assert!(spec.is_some());
        let spec = spec.unwrap();
        // Should have high confidence for wrapping arithmetic
        assert!(spec.confidence > 0.5);
    }

    #[test]
    fn test_arithmetic_spec_gen() {
        let source = r#"fn add(a: i32, b: i32) -> i32 {
    a + b
}"#;
        let spec = generate_for_critical_function("fn add", source, &CriticalityReason::Arithmetic);
        assert!(spec.is_some());
    }
}
