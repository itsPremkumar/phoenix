//! Painting draw commands into a tiny-skia pixmap.
//!
//! [`paint`] converts the pixel-space commands produced by [`crate::render`]
//! into tiny-skia paths and fills or strokes them on a transparent
//! [`Pixmap`]. It is the vector counterpart of [`crate::raster`]: both consume
//! the same [`DrawCommand`] list, so a scene can be inspected pixel-exactly by
//! the pure rasterizer and presented by the window surface through this
//! module.
//!
//! Coordinates are `f64` in the layout and `f32` in tiny-skia. The workspace
//! denies `as` conversions and the standard library has no checked
//! `f64 -> f32` conversion, so `f32_from` performs the IEEE 754 narrowing
//! with integer arithmetic on the bit patterns.
//!
//! The pixmap is premultiplied RGBA. The window surface converts it to the
//! `0RGB` words softbuffer expects; see [`crate::surface`].

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
use tiny_skia::{FillRule, Paint, PathBuilder, Stroke, Transform};

pub use tiny_skia::Pixmap;

use crate::render::{DrawCommand, Point, Rgba};
use crate::text;

/// Largest layout coordinate handed to tiny-skia, in pixels.
///
/// Layout coordinates are bounded by the surface pixel space (about `2^31`),
/// but a hand-built command may carry any `f64`. Clamping keeps every value a
/// finite `f32`; tiny-skia then clips it against the real pixmap, matching the
/// rasterizer's clipping instead of failing on infinity.
const COORDINATE_LIMIT: f64 = 1.0e9;

/// Mantissa width of an `f64`, in bits.
const F64_MANTISSA_BITS: u32 = 52;

/// Exponent field mask of an `f64`.
const F64_EXPONENT_MASK: u64 = 0x7ff;

/// Exponent bias of an `f64`.
const F64_BIAS: i32 = 1023;

/// Sign bit of an `f32`.
const F32_SIGN_BIT: u32 = 0x8000_0000;

/// Exponent field mask of an `f32`.
const F32_EXPONENT_MASK: u32 = 0x7f80_0000;

/// One exponent step of an `f32`.
const F32_EXPONENT_UNIT: u32 = 0x0080_0000;

/// Mantissa mask of an `f32`.
const F32_MANTISSA_MASK: u32 = 0x007f_ffff;

/// Mantissa width of an `f32`, in bits.
const F32_MANTISSA_BITS: i32 = 23;

/// Exponent bias of an `f32`.
const F32_BIAS: i32 = 127;

/// Paint `commands` into a new transparent `width` x `height` pixmap.
///
/// Commands are painted in order; each paint is source-over composited and
/// clipped to the pixmap. A zero-sized surface is a typed error because
/// tiny-skia cannot represent an empty pixmap.
///
/// # Errors
///
/// Returns [`OverlayError::Platform`] when the pixmap cannot be represented or
/// allocated.
pub fn paint(commands: &[DrawCommand], width: u32, height: u32) -> Result<Pixmap, OverlayError> {
    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| {
        OverlayError::Platform(format!(
            "a {width}x{height} pixmap cannot be represented or allocated"
        ))
    })?;
    for command in commands {
        paint_command(&mut pixmap, command)?;
    }
    Ok(pixmap)
}

/// Paint one command onto `pixmap`.
fn paint_command(pixmap: &mut Pixmap, command: &DrawCommand) -> Result<(), OverlayError> {
    match command {
        DrawCommand::FillRect { rect, color } => {
            fill_rect(pixmap, *rect, *color)?;
        }
        DrawCommand::StrokeRect {
            rect,
            color,
            width_px,
        } => {
            if *width_px == 0 {
                return Ok(());
            }
            let path = PathBuilder::from_rect(skia_rect(*rect)?);
            pixmap.stroke_path(
                &path,
                &brush(*color),
                &stroke(*width_px),
                Transform::identity(),
                None,
            );
        }
        DrawCommand::Line {
            from,
            to,
            color,
            width_px,
        } => {
            if *width_px == 0 {
                return Ok(());
            }
            let mut builder = PathBuilder::new();
            builder.move_to(coordinate(from.x), coordinate(from.y));
            builder.line_to(coordinate(to.x), coordinate(to.y));
            if let Some(path) = builder.finish() {
                pixmap.stroke_path(
                    &path,
                    &brush(*color),
                    &stroke(*width_px),
                    Transform::identity(),
                    None,
                );
            }
        }
        DrawCommand::CircleOutline {
            center,
            radius_px,
            color,
            width_px,
        } => {
            if *width_px == 0 || !radius_px.is_finite() || *radius_px <= 0.0 {
                return Ok(());
            }
            let mut builder = PathBuilder::new();
            builder.push_circle(
                coordinate(center.x),
                coordinate(center.y),
                coordinate(*radius_px),
            );
            if let Some(path) = builder.finish() {
                pixmap.stroke_path(
                    &path,
                    &brush(*color),
                    &stroke(*width_px),
                    Transform::identity(),
                    None,
                );
            }
        }
        DrawCommand::TextRun {
            origin,
            text,
            color,
            size_px,
        } => paint_text(pixmap, *origin, text, *color, *size_px)?,
    }
    Ok(())
}

/// Fill one layout rectangle, clipped by the pixmap.
fn fill_rect(pixmap: &mut Pixmap, rect: Rect, color: Rgba) -> Result<(), OverlayError> {
    let path = PathBuilder::from_rect(skia_rect(rect)?);
    pixmap.fill_path(
        &path,
        &brush(color),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Ok(())
}

/// Paint a placeholder text run: one solid block per non-whitespace cell.
///
/// The block model is the one documented by [`crate::raster`]: cells advance
/// by [`text::CHAR_ADVANCE_PX`], each block is inset one pixel, and `size_px`
/// only sets the block height.
fn paint_text(
    pixmap: &mut Pixmap,
    origin: Point,
    text: &str,
    color: Rgba,
    size_px: u32,
) -> Result<(), OverlayError> {
    if size_px < 2 {
        return Ok(());
    }
    let block_height = f64::from(size_px.saturating_sub(2));
    for (index, character) in text.chars().enumerate() {
        if character.is_whitespace() {
            continue;
        }
        let Ok(index) = i32::try_from(index) else {
            return Ok(());
        };
        let cell_left = f64::from(index).mul_add(f64::from(text::CHAR_ADVANCE_PX), origin.x) + 1.0;
        let rect = tiny_skia::Rect::from_xywh(
            coordinate(cell_left),
            coordinate(origin.y + 1.0),
            coordinate(f64::from(text::CHAR_ADVANCE_PX.saturating_sub(2))),
            coordinate(block_height),
        )
        .ok_or_else(|| OverlayError::Platform("a text block is not a finite rectangle".into()))?;
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(
            &path,
            &brush(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    Ok(())
}

/// A layout rectangle as a finite tiny-skia rectangle.
fn skia_rect(rect: Rect) -> Result<tiny_skia::Rect, OverlayError> {
    tiny_skia::Rect::from_xywh(
        coordinate(f64::from(rect.x)),
        coordinate(f64::from(rect.y)),
        coordinate(f64::from(rect.width)),
        coordinate(f64::from(rect.height)),
    )
    .ok_or_else(|| OverlayError::Platform(format!("rectangle {rect:?} is not finite")))
}

/// A solid paint of one command color.
fn brush(color: Rgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint
}

/// A stroke of `width_px` pixels.
fn stroke(width_px: u32) -> Stroke {
    Stroke {
        width: coordinate(f64::from(width_px)),
        ..Stroke::default()
    }
}

/// Clamp a layout coordinate and narrow it to `f32`.
fn coordinate(value: f64) -> f32 {
    if value.is_nan() {
        return 0.0;
    }
    f32_from(value.clamp(-COORDINATE_LIMIT, COORDINATE_LIMIT))
}

/// Narrow an `f64` to the nearest `f32` (round to nearest, ties to even).
///
/// Values beyond the `f32` range become infinity, tiny values round to zero or
/// a subnormal, and a NaN stays NaN. No `as` cast is involved.
fn f32_from(value: f64) -> f32 {
    let bits = value.to_bits();
    let sign = if bits >> 63 == 1 { F32_SIGN_BIT } else { 0 };
    let raw_exponent = (bits >> F64_MANTISSA_BITS) & F64_EXPONENT_MASK;
    let mantissa = bits & ((1_u64 << F64_MANTISSA_BITS) - 1);
    let Ok(raw_exponent) = u32::try_from(raw_exponent) else {
        return f32::NAN;
    };
    if raw_exponent == 0x7ff {
        return if mantissa == 0 {
            f32::from_bits(sign | F32_EXPONENT_MASK)
        } else {
            f32::NAN
        };
    }
    // The significand includes the hidden bit for normal numbers; the
    // exponent factor is adjusted for subnormals, whose significand has no
    // hidden bit.
    let significand = if raw_exponent == 0 {
        mantissa
    } else {
        mantissa | (1_u64 << F64_MANTISSA_BITS)
    };
    if significand == 0 {
        return f32::from_bits(sign);
    }
    let Ok(raw_exponent) = i32::try_from(raw_exponent) else {
        return f32::NAN;
    };
    let effective_exponent = if raw_exponent == 0 { 1 } else { raw_exponent };
    let Ok(highest) = i32::try_from(significand.ilog2()) else {
        return f32::NAN;
    };
    // value = significand * 2^power, so its floor exponent is highest + power.
    let Ok(mantissa_bits) = i32::try_from(F64_MANTISSA_BITS) else {
        return f32::NAN;
    };
    let power = effective_exponent - F64_BIAS - mantissa_bits;
    let exponent = highest.saturating_add(power);
    // The smallest normal f32 has floor exponent 1 - bias; everything below it
    // is subnormal, everything above stays normal until it overflows.
    if exponent >= 1 - F32_BIAS {
        return f32_from_normal(sign, significand, highest, exponent);
    }
    f32_from_subnormal(sign, significand, power)
}

/// Build the `f32` for a value whose floor exponent fits the normal range.
fn f32_from_normal(sign: u32, significand: u64, highest: i32, exponent: i32) -> f32 {
    let shift = highest - F32_MANTISSA_BITS;
    let mut kept = if shift > 0 {
        round_shift(significand, shift)
    } else {
        significand << u32::try_from(-shift).unwrap_or(0)
    };
    let mut field = u32::try_from(exponent + F32_BIAS).unwrap_or(0);
    if kept == 1_u64 << (u32::try_from(F32_MANTISSA_BITS).unwrap_or(23) + 1) {
        // Rounding carried into a new leading bit: step one exponent up.
        kept >>= 1;
        field = field.saturating_add(1);
    }
    if field >= F32_EXPONENT_MASK >> u32::try_from(F32_MANTISSA_BITS).unwrap_or(23) {
        return f32::from_bits(sign | F32_EXPONENT_MASK);
    }
    f32::from_bits(
        sign | (field << u32::try_from(F32_MANTISSA_BITS).unwrap_or(23))
            | (u32::try_from(kept).unwrap_or(0) & F32_MANTISSA_MASK),
    )
}

/// Build the `f32` subnormal (or zero) nearest to `significand * 2^power`.
fn f32_from_subnormal(sign: u32, significand: u64, power: i32) -> f32 {
    // The smallest subnormal is 2^-149, so the value in subnormal units is
    // significand * 2^(power + 149).
    let shift = power.saturating_add(149);
    let fraction = if shift >= 0 {
        significand << u32::try_from(shift).unwrap_or(0)
    } else {
        let discard = -shift;
        if discard >= 64 {
            0
        } else {
            round_shift(significand, discard)
        }
    };
    if fraction >= 1_u64 << u32::try_from(F32_MANTISSA_BITS).unwrap_or(23) {
        // Rounded up into the smallest normal number.
        return f32::from_bits(sign | F32_EXPONENT_UNIT);
    }
    f32::from_bits(sign | u32::try_from(fraction).unwrap_or(0))
}

/// `value / 2^shift`, rounded to nearest with ties to even.
///
/// `shift` must be in `1..=63`.
fn round_shift(value: u64, shift: i32) -> u64 {
    let Ok(shift) = u32::try_from(shift) else {
        return 0;
    };
    if shift == 0 {
        return value;
    }
    if shift >= u64::BITS {
        return 0;
    }
    let kept = value >> shift;
    let remainder = value & ((1_u64 << shift) - 1);
    let half = 1_u64 << (shift - 1);
    if remainder > half || (remainder == half && kept & 1 == 1) {
        kept + 1
    } else {
        kept
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::error::OverlayError;
    use phoenix_desktop_types::geometry::Rect;

    use super::{f32_from, paint};
    use crate::render::{DrawCommand, Point, Rgba};
    use crate::text::width_px;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const WIDTH: u32 = 8;
    const HEIGHT: u32 = 6;

    const WHITE: Rgba = Rgba::new(255, 255, 255, 255);
    const BLUE: Rgba = Rgba::new(0, 0, 255, 255);
    const HALF_RED: Rgba = Rgba::new(255, 0, 0, 128);

    fn pixel(
        pixmap: &super::Pixmap,
        x: u32,
        y: u32,
    ) -> Result<[u8; 4], Box<dyn std::error::Error>> {
        let color = pixmap
            .pixel(x, y)
            .ok_or_else(|| format!("pixel ({x}, {y}) lies outside the pixmap"))?;
        Ok([color.red(), color.green(), color.blue(), color.alpha()])
    }

    fn painted(pixmap: &super::Pixmap) -> u32 {
        pixmap
            .pixels()
            .iter()
            .filter(|color| color.alpha() != 0)
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    fn alpha(pixmap: &super::Pixmap, x: u32, y: u32) -> Result<u8, Box<dyn std::error::Error>> {
        let [_, _, _, alpha] = pixel(pixmap, x, y)?;
        Ok(alpha)
    }

    #[test]
    fn a_filled_rect_paints_exactly_its_pixels() -> TestResult {
        let rect = Rect {
            x: 2,
            y: 1,
            width: 3,
            height: 2,
        };
        let pixmap = paint(
            &[DrawCommand::FillRect { rect, color: WHITE }],
            WIDTH,
            HEIGHT,
        )?;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let inside = (2..5).contains(&x) && (1..3).contains(&y);
                let expected = if inside {
                    [255, 255, 255, 255]
                } else {
                    [0, 0, 0, 0]
                };
                assert_eq!(pixel(&pixmap, x, y)?, expected, "pixel ({x}, {y})");
            }
        }
        Ok(())
    }

    #[test]
    fn a_rect_partially_off_each_edge_is_clipped_not_dropped() -> TestResult {
        let cases = [
            (
                Rect {
                    x: -3,
                    y: 2,
                    width: 5,
                    height: 2,
                },
                4_u32,
            ),
            (
                Rect {
                    x: 6,
                    y: 2,
                    width: 5,
                    height: 2,
                },
                4,
            ),
            (
                Rect {
                    x: 2,
                    y: -3,
                    width: 2,
                    height: 5,
                },
                4,
            ),
            (
                Rect {
                    x: 2,
                    y: 5,
                    width: 2,
                    height: 5,
                },
                2,
            ),
            (
                Rect {
                    x: -100,
                    y: -100,
                    width: 10,
                    height: 10,
                },
                0,
            ),
        ];
        for (rect, expected) in cases {
            let pixmap = paint(
                &[DrawCommand::FillRect { rect, color: WHITE }],
                WIDTH,
                HEIGHT,
            )?;
            assert_eq!(painted(&pixmap), expected, "rect {rect:?}");
        }
        Ok(())
    }

    #[test]
    fn a_stroke_outlines_its_rectangle_without_filling_it() -> TestResult {
        let rect = Rect {
            x: 2,
            y: 2,
            width: 8,
            height: 6,
        };
        let pixmap = paint(
            &[DrawCommand::StrokeRect {
                rect,
                color: WHITE,
                width_px: 2,
            }],
            12,
            10,
        )?;
        // The stroke is centered on the outline, so the edge pixels are painted.
        assert!(alpha(&pixmap, 2, 2)? > 0);
        assert!(alpha(&pixmap, 9, 2)? > 0);
        assert!(alpha(&pixmap, 2, 7)? > 0);
        // The interior stays transparent.
        assert_eq!(alpha(&pixmap, 6, 5)?, 0);
        // Nothing leaks far outside the rectangle.
        assert_eq!(alpha(&pixmap, 0, 0)?, 0);
        assert_eq!(alpha(&pixmap, 11, 9)?, 0);
        // A zero-width stroke paints nothing.
        let pixmap = paint(
            &[DrawCommand::StrokeRect {
                rect,
                color: WHITE,
                width_px: 0,
            }],
            12,
            10,
        )?;
        assert_eq!(painted(&pixmap), 0);
        Ok(())
    }

    #[test]
    fn a_line_from_outside_to_outside_is_clipped_to_the_pixmap() -> TestResult {
        let pixmap = paint(
            &[DrawCommand::Line {
                from: Point { x: -1000.0, y: 2.0 },
                to: Point { x: 1000.0, y: 2.0 },
                color: WHITE,
                width_px: 1,
            }],
            WIDTH,
            HEIGHT,
        )?;
        for x in 0..WIDTH {
            assert!(alpha(&pixmap, x, 2)? > 0, "line pixel {x}");
        }
        // A zero-width line paints nothing.
        let pixmap = paint(
            &[DrawCommand::Line {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 4.0, y: 4.0 },
                color: WHITE,
                width_px: 0,
            }],
            WIDTH,
            HEIGHT,
        )?;
        assert_eq!(painted(&pixmap), 0);
        Ok(())
    }

    #[test]
    fn a_circle_outline_stays_near_its_radius() -> TestResult {
        let center = Point { x: 10.0, y: 10.0 };
        let pixmap = paint(
            &[DrawCommand::CircleOutline {
                center,
                radius_px: 5.0,
                color: WHITE,
                width_px: 1,
            }],
            24,
            24,
        )?;
        let mut count = 0_u32;
        for y in 0..24 {
            for x in 0..24 {
                if alpha(&pixmap, x, y)? == 0 {
                    continue;
                }
                count += 1;
                let distance = (f64::from(x) - center.x).hypot(f64::from(y) - center.y);
                assert!(
                    (3.5..=7.0).contains(&distance),
                    "pixel ({x}, {y}) is {distance} from the center"
                );
            }
        }
        assert!(count > 0);
        // A ring that cannot touch the surface paints nothing.
        let pixmap = paint(
            &[DrawCommand::CircleOutline {
                center: Point {
                    x: -1_000_000.0,
                    y: -1_000_000.0,
                },
                radius_px: 5.0,
                color: WHITE,
                width_px: 2,
            }],
            WIDTH,
            HEIGHT,
        )?;
        assert_eq!(painted(&pixmap), 0);
        // Non-finite or non-positive radii paint nothing.
        for radius_px in [f64::NAN, f64::INFINITY, -4.0, 0.0] {
            let pixmap = paint(
                &[DrawCommand::CircleOutline {
                    center,
                    radius_px,
                    color: WHITE,
                    width_px: 2,
                }],
                WIDTH,
                HEIGHT,
            )?;
            assert_eq!(painted(&pixmap), 0, "radius {radius_px}");
        }
        Ok(())
    }

    #[test]
    fn a_text_run_paints_inside_its_measured_width() -> TestResult {
        let origin = Point { x: 1.0, y: 1.0 };
        let text = "Hi 日";
        let pixmap = paint(
            &[DrawCommand::TextRun {
                origin,
                text: text.into(),
                color: WHITE,
                size_px: 8,
            }],
            40,
            12,
        )?;
        let measured = width_px(text);
        let mut count = 0_u32;
        for y in 0..12 {
            for x in 0..40 {
                if alpha(&pixmap, x, y)? == 0 {
                    continue;
                }
                count += 1;
                assert!(
                    (1..1 + measured).contains(&x),
                    "painted x={x} outside the measured width {measured}"
                );
            }
        }
        // Three glyphs (the space paints nothing), each a 6 x 6 block.
        assert_eq!(count, 3 * 6 * 6);
        // No block fits in a one-pixel-tall run.
        let pixmap = paint(
            &[DrawCommand::TextRun {
                origin,
                text: "Hi".into(),
                color: WHITE,
                size_px: 0,
            }],
            40,
            12,
        )?;
        assert_eq!(painted(&pixmap), 0);
        Ok(())
    }

    #[test]
    fn opaque_paint_replaces_the_destination() -> TestResult {
        let surface = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        let pixmap = paint(
            &[
                DrawCommand::FillRect {
                    rect: surface,
                    color: BLUE,
                },
                DrawCommand::FillRect {
                    rect: surface,
                    color: Rgba::new(200, 100, 50, 255),
                },
            ],
            2,
            2,
        )?;
        assert_eq!(pixel(&pixmap, 1, 1)?, [200, 100, 50, 255]);
        Ok(())
    }

    #[test]
    fn translucent_paint_composes_source_over() -> TestResult {
        let surface = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        // Half-alpha red over opaque blue: mostly red, some blue, opaque.
        let pixmap = paint(
            &[
                DrawCommand::FillRect {
                    rect: surface,
                    color: BLUE,
                },
                DrawCommand::FillRect {
                    rect: surface,
                    color: HALF_RED,
                },
            ],
            2,
            2,
        )?;
        let [red, green, blue, alpha] = pixel(&pixmap, 0, 0)?;
        assert_eq!(alpha, 255);
        assert_eq!(green, 0);
        assert!((127..=128).contains(&red), "red {red}");
        assert!((127..=128).contains(&blue), "blue {blue}");
        // Two half-alpha white layers accumulate alpha instead of saturating.
        let half_white = Rgba::new(255, 255, 255, 128);
        let pixmap = paint(
            &[
                DrawCommand::FillRect {
                    rect: surface,
                    color: half_white,
                },
                DrawCommand::FillRect {
                    rect: surface,
                    color: half_white,
                },
            ],
            2,
            2,
        )?;
        let [red, _, _, alpha] = pixel(&pixmap, 0, 0)?;
        assert!((191..=192).contains(&red), "red {red}");
        assert!((191..=192).contains(&alpha), "alpha {alpha}");
        // Half-alpha white over nothing keeps its color and half alpha.
        let pixmap = paint(
            &[DrawCommand::FillRect {
                rect: surface,
                color: half_white,
            }],
            2,
            2,
        )?;
        let [red, green, blue, alpha] = pixel(&pixmap, 0, 0)?;
        assert_eq!([red, green, blue], [128, 128, 128]);
        assert_eq!(alpha, 128);
        Ok(())
    }

    #[test]
    fn huge_coordinates_clip_without_failing() -> TestResult {
        let pixmap = paint(
            &[
                DrawCommand::FillRect {
                    rect: Rect {
                        x: i32::MIN,
                        y: i32::MIN,
                        width: u32::MAX,
                        height: u32::MAX,
                    },
                    color: WHITE,
                },
                DrawCommand::Line {
                    from: Point {
                        x: -1.0e300,
                        y: -1.0e300,
                    },
                    to: Point {
                        x: 1.0e300,
                        y: 1.0e300,
                    },
                    color: WHITE,
                    width_px: 2,
                },
                DrawCommand::Line {
                    from: Point {
                        x: f64::NAN,
                        y: f64::NAN,
                    },
                    to: Point { x: 3.0, y: 2.0 },
                    color: WHITE,
                    width_px: 1,
                },
                DrawCommand::CircleOutline {
                    center: Point {
                        x: f64::MAX,
                        y: f64::MAX,
                    },
                    radius_px: f64::MAX,
                    color: WHITE,
                    width_px: 2,
                },
                DrawCommand::TextRun {
                    origin: Point {
                        x: -1.0e300,
                        y: 1.0e300,
                    },
                    text: "huge".into(),
                    color: WHITE,
                    size_px: u32::MAX,
                },
            ],
            4,
            3,
        )?;
        // The painter returned and every pixel stayed addressable.
        for y in 0..3 {
            for x in 0..4 {
                let _ = pixel(&pixmap, x, y)?;
            }
        }
        Ok(())
    }

    #[test]
    fn a_zero_sized_surface_is_a_typed_error() {
        assert!(matches!(paint(&[], 0, 0), Err(OverlayError::Platform(_))));
        assert!(matches!(paint(&[], 5, 0), Err(OverlayError::Platform(_))));
    }

    #[test]
    fn an_unrepresentable_pixmap_size_is_a_typed_error() {
        assert!(matches!(
            paint(&[], u32::MAX, u32::MAX),
            Err(OverlayError::Platform(_))
        ));
    }

    #[test]
    fn f64_narrows_to_f32_with_ieee_rounding() {
        fn assert_exact(actual: f32, expected: f32) {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "expected {expected}, got {actual}"
            );
        }
        assert_exact(f32_from(0.0), 0.0);
        assert_eq!(f32_from(0.0).to_bits(), 0);
        assert_exact(f32_from(1.0), 1.0);
        assert_exact(f32_from(0.5), 0.5);
        assert_exact(f32_from(100.5), 100.5);
        assert_exact(f32_from(-3.25), -3.25);
        assert_exact(f32_from(0.1), 0.1_f32);
        assert_exact(f32_from(f64::from(f32::MIN_POSITIVE)), f32::MIN_POSITIVE);
        // Below the smallest subnormal everything rounds to zero.
        assert_exact(f32_from(1.0e-300), 0.0);
        assert_eq!(f32_from(-1.0e-300).to_bits(), (-0.0_f32).to_bits());
        // Beyond the largest finite value it saturates to infinity.
        assert_exact(f32_from(1.0e300), f32::INFINITY);
        assert_exact(f32_from(-1.0e300), f32::NEG_INFINITY);
        assert_exact(f32_from(f64::INFINITY), f32::INFINITY);
        assert!(f32_from(f64::NAN).is_nan());
        // A value exactly between two f32s rounds to the even one.
        let even = 1.0_f32;
        let odd = f32::from_bits(even.to_bits() + 1);
        let midpoint = f64::midpoint(f64::from(even), f64::from(odd));
        assert_exact(f32_from(midpoint), even);
        // Just above the midpoint rounds up, just below rounds down.
        assert_exact(f32_from(midpoint + 1.0e-12), odd);
        assert_exact(f32_from(midpoint - 1.0e-12), even);
    }
}
