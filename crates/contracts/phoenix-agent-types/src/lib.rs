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

impl Serialize for JsNumber {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        if v.is_finite()
            && v.fract() == 0.0
            && v.abs() < 9.007_199_254_740_992e15
            && let Some(whole) = serde_json::Number::from_f64(v).and_then(|n| n.as_i64())
        {
            serializer.serialize_i64(whole)
        } else {
            serializer.serialize_f64(v)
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
