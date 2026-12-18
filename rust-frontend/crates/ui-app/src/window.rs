//! Native window setup and the eframe application shell.

use eframe::egui;
use ui_core::config::UiConfig;

/// Number of significand bits stored in an `f32`.
const SIGNIFICAND_BITS: u32 = 23;

/// Exponent bias of an `f32`.
const EXPONENT_BIAS: u32 = 127;

/// Mask of the stored `f32` significand.
const SIGNIFICAND_MASK: u32 = (1 << SIGNIFICAND_BITS) - 1;

/// Window options derived from the typed UI configuration.
#[derive(Debug)]
pub struct WindowOptions;

impl WindowOptions {
    /// Maps every window setting from `config` onto eframe's native options.
    #[must_use]
    pub fn from_config(config: &UiConfig) -> eframe::NativeOptions {
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title(config.window.title.clone())
                .with_inner_size([points(config.window.width), points(config.window.height)])
                .with_min_inner_size([
                    points(config.window.min_width),
                    points(config.window.min_height),
                ])
                .with_resizable(config.window.resizable)
                .with_decorations(config.window.decorations),
            ..eframe::NativeOptions::default()
        }
    }
}

/// Converts a logical pixel count to egui points.
///
/// Rounds to nearest, ties to even, matching an `as f32` conversion without a
/// precision-loss cast.
fn points(value: u32) -> f32 {
    if value == 0 {
        return 0.0;
    }
    let exponent = value.ilog2();
    if exponent <= SIGNIFICAND_BITS {
        let significand = value << (SIGNIFICAND_BITS - exponent);
        return f32::from_bits(
            ((exponent + EXPONENT_BIAS) << SIGNIFICAND_BITS) | (significand & SIGNIFICAND_MASK),
        );
    }
    let shift = exponent - SIGNIFICAND_BITS;
    let mut significand = value >> shift;
    let remainder = value & ((1 << shift) - 1);
    let halfway = 1 << (shift - 1);
    if remainder > halfway || (remainder == halfway && significand % 2 == 1) {
        significand += 1;
    }
    let mut exponent = exponent;
    if significand == 1 << 24 {
        significand >>= 1;
        exponent += 1;
    }
    f32::from_bits(
        ((exponent + EXPONENT_BIAS) << SIGNIFICAND_BITS) | (significand & SIGNIFICAND_MASK),
    )
}
