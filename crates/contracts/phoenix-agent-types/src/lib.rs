pub mod ai;
pub mod compaction;
pub mod daemon;
pub mod goal;
pub use phoenix_agent_types_incident::incident;
pub mod memory_release;
pub use phoenix_agent_types_platform::platform;
pub mod session;
pub mod skill_blocks;
pub mod slash_commands;
pub mod themes;
pub mod usage;

use serde::{Deserialize, Serialize};

pub type JsonMap = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct JsNumber(pub f64);

impl JsNumber {
    #[must_use]
    pub fn as_f64(self) -> f64 {
        self.0
    }
}

impl From<f64> for JsNumber {
    fn from(v: f64) -> Self {
        JsNumber(v)
    }
}

/// Converts a `u64` to the nearest `f64` without an integer-to-float cast.
///
/// `f64` cannot represent every 64-bit integer exactly; assembling the value
/// from two exactly representable `u32` halves rounds once at the final
/// addition, which matches the rounding of a native conversion.
fn u64_as_f64(value: u64) -> f64 {
    let high = f64::from(u32::try_from(value >> 32).unwrap_or(0));
    let low = f64::from(u32::try_from(value & u64::from(u32::MAX)).unwrap_or(0));
    high * 4_294_967_296.0 + low
}

fn i64_as_f64(value: i64) -> f64 {
    let magnitude = u64_as_f64(value.unsigned_abs());
    if value < 0 {
        -magnitude
    } else {
        magnitude
    }
}

impl From<i64> for JsNumber {
    fn from(v: i64) -> Self {
        JsNumber(i64_as_f64(v))
    }
}

impl From<u64> for JsNumber {
    fn from(v: u64) -> Self {
        JsNumber(u64_as_f64(v))
    }
}

/// Converts a finite whole-number `f64` strictly below `2^53` into its exact
/// `i64` representation without `as` casts.
fn f64_to_exact_safe_i64(value: f64) -> Option<i64> {
    if !value.is_finite() || value.fract() != 0.0 || value.abs() >= 9_007_199_254_740_992.0 {
        return None;
    }
    if value == 0.0 {
        return Some(0);
    }
    let bits = value.abs().to_bits();
    let biased_exp = u32::try_from((bits >> 52) & 0x7ff).ok()?;
    let exp = biased_exp.checked_sub(1023)?;
    let shift = 52_u32.checked_sub(exp)?;
    let mantissa = (bits & 0x000f_ffff_ffff_ffff) | (1_u64 << 52);
    let magnitude = mantissa >> shift;
    if (magnitude << shift) != mantissa {
        return None;
    }
    let signed = i64::try_from(magnitude).ok()?;
    Some(if value.is_sign_negative() {
        -signed
    } else {
        signed
    })
}

impl Serialize for JsNumber {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(whole) = f64_to_exact_safe_i64(self.0) {
            serializer.serialize_i64(whole)
        } else {
            serializer.serialize_f64(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for JsNumber {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = JsNumber;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON number")
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(JsNumber(u64_as_f64(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(JsNumber(i64_as_f64(v)))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(JsNumber(v))
            }
        }
        deserializer.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::{f64_to_exact_safe_i64, JsNumber};

    #[test]
    fn converts_exact_safe_integers_to_i64() {
        assert_eq!(f64_to_exact_safe_i64(0.0), Some(0));
        assert_eq!(f64_to_exact_safe_i64(-0.0), Some(0));
        assert_eq!(f64_to_exact_safe_i64(1011.0), Some(1011));
        assert_eq!(f64_to_exact_safe_i64(-42.0), Some(-42));
        assert_eq!(f64_to_exact_safe_i64(1.5), None);
        assert_eq!(
            f64_to_exact_safe_i64(9_007_199_254_740_991.0),
            Some(9_007_199_254_740_991)
        );
        assert_eq!(f64_to_exact_safe_i64(9_007_199_254_740_992.0), None);
    }

    #[test]
    fn serializes_js_number_integers_without_decimal_suffix() -> serde_json::Result<()> {
        assert_eq!(serde_json::to_string(&JsNumber(0.0))?, "0");
        assert_eq!(serde_json::to_string(&JsNumber(-0.0))?, "0");
        assert_eq!(serde_json::to_string(&JsNumber(1011.0))?, "1011");
        assert_eq!(serde_json::to_string(&JsNumber(-42.0))?, "-42");
        assert_eq!(serde_json::to_string(&JsNumber(1.5))?, "1.5");
        assert_eq!(
            serde_json::to_string(&JsNumber(9_007_199_254_740_991.0))?,
            "9007199254740991"
        );

        let boundary = serde_json::to_value(JsNumber(9_007_199_254_740_992.0))?;
        assert!(boundary.is_f64());
        assert!(!boundary.is_i64());
        assert!(!boundary.is_u64());
        assert_eq!(
            boundary.as_f64().map(f64::to_bits),
            Some(9_007_199_254_740_992.0_f64.to_bits())
        );
        Ok(())
    }
}
