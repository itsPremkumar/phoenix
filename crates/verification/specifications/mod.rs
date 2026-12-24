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
        CriticalityReason::FFI => SpecificationCategory::FFI,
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

    let (precondition, postcondition, loop_invariants, flags, confidence) = match criticality {
        CriticalityReason::Arithmetic => arithmetic_specification(source, category.clone()),
        CriticalityReason::Unsafe => unsafe_specification(source, category.clone()),
        CriticalityReason::FFI => ffi_specification(source, category.clone()),
        CriticalityReason::Concurrency => concurrency_specification(source, category.clone()),
        CriticalityReason::Invariant => invariant_specification(source, category.clone()),
        CriticalityReason::Model => model_specification(source, category.clone()),
        CriticalityReason::Performance => performance_specification(source, category.clone()),
        CriticalityReason::Security => security_specification(source, category.clone()),
        CriticalityReason::Configuration => (
            None,
            None,
            Vec::new(),
            SpecificationFlags::NeedsManualReview,
            0.3,
        ),
        CriticalityReason::Other(_) => (
            None,
            None,
            Vec::new(),
            SpecificationFlags::NeedsManualReview,
            0.3,
        ),
    };

    Some(AutoSpecification {
        path: function_path.to_string(),
        precondition,
        postcondition,
        loop_invariants,
        category,
        confidence,
        generation_flags: flags,
    })
}

/// Generate arithmetic specification candidates.
fn arithmetic_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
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

        (precondition, postcondition, invariants, flags, confidence)
    } else if has_explicit_params {
        // Normal function without explicit wrapping - still generate candidates
        (
            Some("/* Precondition: inputs are valid numeric values */".to_string()),
            Some("/* Postcondition: result is consistent with inputs */".to_string()),
            invariants,
            SpecificationFlags::PatternBased,
            0.5,
        )
    } else {
        (None, None, invariants, flags, confidence)
    }
}

/// Generate unsafe code specification candidates.
fn unsafe_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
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

    let precondition = if is_unsafe_fn || has_raw_ptr || has_ffi {
        Some("/* Precondition: all safety invariants established */".to_string())
    } else {
        None
    };

    let postcondition = if is_unsafe_fn || has_raw_ptr || has_ffi {
        Some("/* Postcondition: all safety invariants restored */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate FFI specification candidates.
fn ffi_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let mut flags = SpecificationFlags::Comparative;
    let mut confidence = 0.5;

    // Check for C FFI patterns
    let has_c_ffi =
        source.contains("c_str") || source.contains("c_char") || source.contains("c_types");

    // Check for OsString/OsVec patterns
    let has_os_str = source.contains("os_str") || source.contains("os_string");

    if has_c_ffi {
        invariants.push("/* FFI invariant: C string is null-terminated */".to_string());
        invariants
            .push("/* FFI invariant: C function does not mutate Phoenix state */".to_string());
        flags = SpecificationFlags::HighConfidence;
        confidence = 0.8;
    }

    if has_os_str {
        invariants.push("/* OS string invariant: valid OS encoding */".to_string());
    }

    let precondition = if has_c_ffi || has_os_str {
        Some("/* Precondition: OS/C FFI arguments are valid */".to_string())
    } else {
        None
    };

    let postcondition = if has_c_ffi || has_os_str {
        Some("/* Postcondition: FFI call completed without corruption */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate concurrency specification candidates.
fn concurrency_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let mut flags = SpecificationFlags::PatternBased;
    let mut confidence = 0.5;

    // Check for mutex patterns
    let has_mutex = source.contains("Mutex") || source.contains("mutex");

    // Check for atomic operations
    let has_atomic = source.contains("atomic") || source.contains("Atomic");

    // Check for RwLock patterns
    let has_rwlock = source.contains("RwLock") || source.contains("rwlock");

    if has_mutex {
        invariants.push(
            "/* Concurrency invariant: mutex is held exclusively when accessed */".to_string(),
        );
        invariants
            .push("/* Concurrency invariant: mutex is released on all exit paths */".to_string());
        flags = SpecificationFlags::NeedsManualReview;
        confidence = 0.6;
    }

    if has_atomic {
        invariants
            .push("/* Concurrency invariant: atomic operation is linearizable */".to_string());
        flags = SpecificationFlags::HighConfidence;
        confidence = 0.75;
    }

    if has_rwlock {
        invariants.push("/* Concurrency invariant: RwLock write lock is exclusive */".to_string());
    }

    let precondition = if has_mutex || has_atomic || has_rwlock {
        Some("/* Precondition: proper synchronization primitives are initialized */".to_string())
    } else {
        None
    };

    let postcondition = if has_mutex || has_atomic || has_rwlock {
        Some("/* Postcondition: locks are released, state is consistent */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate invariant specification candidates.
fn invariant_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let flags = SpecificationFlags::PatternBased;
    let mut confidence = 0.5;

    // Look for common invariant patterns in the source
    // e.g., "assert!", "maintain", "ensure" comments

    if source.contains("invariant") || source.contains("Invariant") {
        invariants.push("/* Documented invariant: see code comments */".to_string());
        confidence = 0.7;
    }

    if source.contains("assert") {
        invariants.push("/* Assertion-backed invariant */".to_string());
    }

    let precondition = if !invariants.is_empty() {
        Some("/* Precondition: invariant holds on entry */".to_string())
    } else {
        None
    };

    let postcondition = if !invariants.is_empty() {
        Some("/* Postcondition: invariant holds on exit */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate model-related specification candidates.
fn model_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let flags = SpecificationFlags::PatternBased;
    let confidence = 0.4;

    // Model-related patterns
    if source.contains("model") || source.contains("Model") {
        invariants.push("/* Model invariant: input preprocessing is deterministic */".to_string());
    }

    if source.contains("prompt") || source.contains("Prompt") {
        invariants.push("/* Model invariant: prompt handling is side-effect free */".to_string());
    }

    let precondition = if !invariants.is_empty() {
        Some("/* Precondition: model inputs are valid */".to_string())
    } else {
        None
    };

    let postcondition = if !invariants.is_empty() {
        Some("/* Postcondition: model output is consistent with input */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate performance-related specification candidates.
fn performance_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let flags = SpecificationFlags::PatternBased;
    let confidence = 0.4;

    // Look for performance-critical patterns
    if source.contains("loop") || source.contains("Loop") {
        invariants.push("/* Performance invariant: loop termination is guaranteed */".to_string());
    }

    let precondition = if !invariants.is_empty() {
        Some("/* Precondition: inputs are within expected performance bounds */".to_string())
    } else {
        None
    };

    let postcondition = if !invariants.is_empty() {
        Some("/* Postcondition: execution time within expected bounds */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
}

/// Generate security-related specification candidates.
fn security_specification(
    source: &str,
    _category: SpecificationCategory,
) -> (
    Option<String>,
    Option<String>,
    Vec<String>,
    SpecificationFlags,
    f64,
) {
    let mut invariants = Vec::new();
    let flags = SpecificationFlags::PatternBased;
    let confidence = 0.5;

    // Security-focused patterns
    if source.contains("sanitize") || source.contains("Sanitize") {
        invariants.push("/* Security invariant: input is validated/sanitized */".to_string());
    }

    if source.contains("validate") || source.contains("Validate") {
        invariants.push("/* Security invariant: input validation is performed */".to_string());
    }

    let precondition = if !invariants.is_empty() {
        Some("/* Precondition: security checks are performed */".to_string())
    } else {
        None
    };

    let postcondition = if !invariants.is_empty() {
        Some("/* Postcondition: no security violations detected */".to_string())
    } else {
        None
    };

    (precondition, postcondition, invariants, flags, confidence)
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
    for i in (start_line + 1)..lines.len() {
        let next_line = lines[i];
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
        let spec = generate_for_critical_function("fn c_puts", source, &CriticalityReason::FFI);
        assert!(spec.is_some());
        let spec = spec.unwrap();
        assert_eq!(spec.category, SpecificationCategory::FFI);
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
