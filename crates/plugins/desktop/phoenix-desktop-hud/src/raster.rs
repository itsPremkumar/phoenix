//! Pure software rasterization: draw commands become an `RGBA8` framebuffer.
//!
//! [`rasterize`] paints the pixel-space commands produced by [`crate::render`]
//! into a [`Raster`]: a checked, row-major buffer of 8-bit RGBA pixels. Rows
//! are tightly packed, so the byte stride of a row is `width * 4` (see
//! [`Raster::stride`]) and pixel `(x, y)` starts at `y * stride + x * 4`.
//!
//! Everything here is pure: no window, graphics API or operating-system call
//! is made. Painting is deterministic and clipped:
//!
//! - Every coordinate is clipped against the framebuffer and every paint is a
//!   source-over alpha blend, so negative or huge coordinates can never
//!   panic, wrap or touch memory outside the buffer. Layout points are `f64`;
//!   they are converted to pixels with floor semantics and saturate at
//!   `2^52` pixels, far beyond any real surface.
//! - [`DrawCommand::StrokeRect`] strokes lie inside the rectangle: the outer
//!   edge follows the rectangle and the stroke extends inward by `width_px`.
//! - [`DrawCommand::Line`] and [`DrawCommand::CircleOutline`] stamp a square
//!   brush of `width_px` on every centerline pixel. Overlapping stamps blend
//!   the same color more than once, which is invisible for opaque colors.
//! - [`DrawCommand::TextRun`] is a placeholder until a font backend exists:
//!   every non-whitespace character paints one solid block inside its
//!   [`crate::text::CHAR_ADVANCE_PX`] cell, whatever the character is.

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;

use crate::render::{DrawCommand, Point, Rgba};
use crate::text;

/// Bytes per pixel in the framebuffer.
const BYTES_PER_PIXEL: usize = 4;

/// Maximum value of one 8-bit channel.
const CHANNEL_MAX: u32 = 255;

/// Mantissa width of an `f64`, in bits.
const MANTISSA_BITS: i64 = 52;

/// Exponent field mask of an `f64`.
const EXPONENT_MASK: u64 = 0x7ff;

/// Exponent bias of an `f64`.
const EXPONENT_BIAS: i64 = 1023;

/// Saturation bound for coordinates converted from `f64`, in pixels.
///
/// Draw commands may legally carry any `f64`; clipping only needs to know
/// that a coordinate is far outside the framebuffer. Saturating at `2^52`
/// keeps conversions exact for every value an `f64` can still count units
/// in, and leaves the `i64` line arithmetic (differences up to `2^53`,
/// Bresenham error terms up to `2^54`) far from overflow.
const COORD_LIMIT: i64 = 1 << 52;

/// [`COORD_LIMIT`] as an `f64`: `2^52` has exponent field `1023 + 52` and a
/// zero mantissa.
const COORD_LIMIT_F64: f64 = f64::from_bits((1023 + 52) << 52);

/// A `width` x `height` `RGBA8` framebuffer with tightly packed rows.
///
/// Pixels are stored row by row, four bytes per pixel in red, green, blue,
/// alpha order. The byte stride of a row is `width * 4` with no padding; a
/// raster with zero width or height holds no pixels and reports a stride of
/// zero. The initial contents are fully transparent black.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    width: u32,
    height: u32,
    stride: usize,
    pixels: Vec<u8>,
}

impl Raster {
    /// Allocate a transparent raster.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError::Platform`] when the pixel buffer length does
    /// not fit the address space or the allocator cannot reserve it.
    pub fn new(width: u32, height: u32) -> Result<Self, OverlayError> {
        let stride = if width == 0 || height == 0 {
            0
        } else {
            let Ok(width_bytes) = usize::try_from(width) else {
                return Err(OverlayError::Platform(format!(
                    "raster width {width} does not fit the address space"
                )));
            };
            let Some(stride) = width_bytes.checked_mul(BYTES_PER_PIXEL) else {
                return Err(OverlayError::Platform(format!(
                    "raster width {width} overflows the row stride"
                )));
            };
            stride
        };
        let length = if stride == 0 {
            0
        } else {
            let Ok(rows) = usize::try_from(height) else {
                return Err(OverlayError::Platform(format!(
                    "raster height {height} does not fit the address space"
                )));
            };
            let Some(length) = stride.checked_mul(rows) else {
                return Err(OverlayError::Platform(format!(
                    "raster {width}x{height} overflows the address space"
                )));
            };
            length
        };
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(length).map_err(|error| {
            OverlayError::Platform(format!(
                "cannot allocate a {width}x{height} raster: {error}"
            ))
        })?;
        pixels.resize(length, 0);
        Ok(Self {
            width,
            height,
            stride,
            pixels,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Bytes per row: `width * 4`, or zero when the raster has no area.
    #[must_use]
    pub const fn stride(&self) -> usize {
        self.stride
    }

    /// The raw `RGBA8` bytes, row by row.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.pixels
    }

    /// The color of one pixel, or `None` when `(x, y)` lies outside.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgba> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let Ok(row) = usize::try_from(y) else {
            return None;
        };
        let row_start = row.checked_mul(self.stride)?;
        let Ok(column) = usize::try_from(x) else {
            return None;
        };
        let offset = column.checked_mul(BYTES_PER_PIXEL)?;
        let start = row_start.checked_add(offset)?;
        let end = start.checked_add(BYTES_PER_PIXEL)?;
        let pixel = self.pixels.get(start..end)?;
        Some(Rgba::new(
            *pixel.first()?,
            *pixel.get(1)?,
            *pixel.get(2)?,
            *pixel.get(3)?,
        ))
    }

    /// Paint one command, clipping it against this raster.
    fn paint(&mut self, command: &DrawCommand) {
        match command {
            DrawCommand::FillRect { rect, color } => self.fill_rect(*rect, *color),
            DrawCommand::StrokeRect {
                rect,
                color,
                width_px,
            } => self.stroke_rect(*rect, *color, *width_px),
            DrawCommand::Line {
                from,
                to,
                color,
                width_px,
            } => self.draw_line(*from, *to, *color, *width_px),
            DrawCommand::CircleOutline {
                center,
                radius_px,
                color,
                width_px,
            } => self.draw_circle(*center, *radius_px, *color, *width_px),
            DrawCommand::TextRun {
                origin,
                text,
                color,
                size_px,
            } => self.draw_text(*origin, text, *color, *size_px),
        }
    }

    /// Fill a rectangle, clipped to the raster.
    fn fill_rect(&mut self, rect: Rect, color: Rgba) {
        let left = i64::from(rect.x);
        let top = i64::from(rect.y);
        self.fill_span(
            left,
            left.saturating_add(i64::from(rect.width)),
            top,
            top.saturating_add(i64::from(rect.height)),
            color,
        );
    }

    /// Stroke the inside of a rectangle, clipped to the raster.
    ///
    /// The outer edge follows the rectangle and the stroke extends inward by
    /// `width_px`; a stroke at least half as wide as the rectangle fills it.
    /// Each pixel is blended once, whatever the stroke width.
    fn stroke_rect(&mut self, rect: Rect, color: Rgba, width_px: u32) {
        if width_px == 0 {
            return;
        }
        let outer_left = i64::from(rect.x);
        let outer_top = i64::from(rect.y);
        let outer_right = outer_left.saturating_add(i64::from(rect.width));
        let outer_bottom = outer_top.saturating_add(i64::from(rect.height));
        let stroke = i64::from(width_px);
        let (left, right) = clip_span(outer_left, outer_right, self.width);
        let (top, bottom) = clip_span(outer_top, outer_bottom, self.height);
        if left >= right || top >= bottom {
            return;
        }
        let inner_left = outer_left.saturating_add(stroke);
        let inner_top = outer_top.saturating_add(stroke);
        let inner_right = outer_right.saturating_sub(stroke);
        let inner_bottom = outer_bottom.saturating_sub(stroke);
        for y in top..bottom {
            let on_horizontal_edge = y < inner_top || y >= inner_bottom;
            for x in left..right {
                if on_horizontal_edge || x < inner_left || x >= inner_right {
                    self.blend(x, y, color);
                }
            }
        }
    }

    /// Draw a line with a square brush of `width_px`, clipped to the raster.
    fn draw_line(&mut self, from: Point, to: Point, color: Rgba, width_px: u32) {
        if width_px == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let max_x = f64::from(self.width.saturating_sub(1));
        let max_y = f64::from(self.height.saturating_sub(1));
        let Some((start_x, start_y, end_x, end_y)) = clip_segment(
            clip_input(from.x),
            clip_input(from.y),
            clip_input(to.x),
            clip_input(to.y),
            max_x,
            max_y,
        ) else {
            return;
        };
        let start_x = pixel_floor(start_x.clamp(0.0, max_x));
        let start_y = pixel_floor(start_y.clamp(0.0, max_y));
        let end_x = pixel_ceil(end_x).clamp(0, i64::from(self.width.saturating_sub(1)));
        let end_y = pixel_ceil(end_y).clamp(0, i64::from(self.height.saturating_sub(1)));
        self.bresenham(start_x, start_y, end_x, end_y, color, width_px);
    }

    /// Walk the centerline with Bresenham and stamp the brush at each pixel.
    fn bresenham(
        &mut self,
        start_x: i64,
        start_y: i64,
        end_x: i64,
        end_y: i64,
        color: Rgba,
        width_px: u32,
    ) {
        let half = i64::from(width_px >> 1);
        let extent = i64::from(width_px);
        let delta_x = (end_x - start_x).abs();
        let delta_y = -(end_y - start_y).abs();
        let step_x = if start_x < end_x { 1 } else { -1 };
        let step_y = if start_y < end_y { 1 } else { -1 };
        let mut error = delta_x + delta_y;
        let mut x = start_x;
        let mut y = start_y;
        loop {
            self.stamp_brush(x - half, y - half, extent, color);
            if x == end_x && y == end_y {
                break;
            }
            let doubled = 2 * error;
            if doubled >= delta_y {
                error += delta_y;
                x += step_x;
            }
            if doubled <= delta_x {
                error += delta_x;
                y += step_y;
            }
        }
    }

    /// Paint a `width` x `width` square whose top-left corner is `(left, top)`.
    fn stamp_brush(&mut self, left: i64, top: i64, width: i64, color: Rgba) {
        self.fill_span(
            left,
            left.saturating_add(width),
            top,
            top.saturating_add(width),
            color,
        );
    }

    /// Draw a circle outline with a square brush, clipped to the raster.
    ///
    /// A non-finite or negative radius paints nothing; a zero radius paints a
    /// single brush stamp at the center. Rings that cannot reach the surface
    /// are skipped before the midpoint walk starts; a ring that does reach it
    /// costs time linear in the radius, which is bounded by the surface
    /// diagonal plus the brush width.
    fn draw_circle(&mut self, center: Point, radius_px: f64, color: Rgba, width_px: u32) {
        if width_px == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        if !radius_px.is_finite() || radius_px < 0.0 {
            return;
        }
        let center_x = clip_input(center.x);
        let center_y = clip_input(center.y);
        let max_x = f64::from(self.width.saturating_sub(1));
        let max_y = f64::from(self.height.saturating_sub(1));
        let radius = radius_px.min(COORD_LIMIT_F64);
        let brush_reach = f64::from(width_px) + 1.0;
        let gap_x = if center_x < 0.0 {
            -center_x
        } else if center_x > max_x {
            center_x - max_x
        } else {
            0.0
        };
        let gap_y = if center_y < 0.0 {
            -center_y
        } else if center_y > max_y {
            center_y - max_y
        } else {
            0.0
        };
        let nearest = gap_x.hypot(gap_y);
        let far_x = (center_x - 0.0).abs().max((center_x - max_x).abs());
        let far_y = (center_y - 0.0).abs().max((center_y - max_y).abs());
        let farthest = far_x.hypot(far_y);
        if radius + brush_reach < nearest || radius - brush_reach > farthest {
            return;
        }
        let half = i64::from(width_px >> 1);
        let extent = i64::from(width_px);
        let center_x = pixel_floor(center_x);
        let center_y = pixel_floor(center_y);
        let mut x = pixel_floor(radius);
        let mut y = 0_i64;
        let mut decision = 1 - x;
        while x >= y {
            for (pixel_x, pixel_y) in [
                (center_x + x, center_y + y),
                (center_x + y, center_y + x),
                (center_x - y, center_y + x),
                (center_x - x, center_y + y),
                (center_x - x, center_y - y),
                (center_x - y, center_y - x),
                (center_x + y, center_y - x),
                (center_x + x, center_y - y),
            ] {
                self.stamp_brush(pixel_x - half, pixel_y - half, extent, color);
            }
            y += 1;
            if decision <= 0 {
                decision += 2 * y + 1;
            } else {
                x -= 1;
                decision += 2 * (y - x) + 1;
            }
        }
    }

    /// Draw a text run as placeholder glyph blocks, clipped to the raster.
    ///
    /// Until a font backend exists, each non-whitespace character paints a
    /// solid block filling its cell inset by one pixel on every side. Cells
    /// advance by [`text::CHAR_ADVANCE_PX`] whatever `size_px` is; `size_px`
    /// only sets the block height. A run with `size_px < 2` paints nothing
    /// because no block fits.
    fn draw_text(&mut self, origin: Point, text: &str, color: Rgba, size_px: u32) {
        if size_px < 2 {
            return;
        }
        let left = pixel_floor(origin.x);
        let top = pixel_floor(origin.y);
        let cell = i64::from(text::CHAR_ADVANCE_PX);
        let block_height = i64::from(size_px) - 2;
        for (index, character) in text.chars().enumerate() {
            if character.is_whitespace() {
                continue;
            }
            let Ok(index) = i64::try_from(index) else {
                return;
            };
            let cell_left = left.saturating_add(index.saturating_mul(cell));
            let cell_right = cell_left.saturating_add(cell);
            self.fill_span(
                cell_left.saturating_add(1),
                cell_right.saturating_sub(1),
                top.saturating_add(1),
                top.saturating_add(1).saturating_add(block_height),
                color,
            );
        }
    }

    /// Paint every pixel in `[left, right)` x `[top, bottom)`, clipped.
    fn fill_span(&mut self, left: i64, right: i64, top: i64, bottom: i64, color: Rgba) {
        let (left, right) = clip_span(left, right, self.width);
        let (top, bottom) = clip_span(top, bottom, self.height);
        if left >= right || top >= bottom {
            return;
        }
        for y in top..bottom {
            for x in left..right {
                self.blend(x, y, color);
            }
        }
    }

    /// Alpha-blend `color` over one pixel; coordinates outside are dropped.
    ///
    /// `x` and `y` are already-clipped pixel indices in `i64` form; the
    /// conversions below are checked so an absurd value can never wrap into
    /// the buffer.
    fn blend(&mut self, x: i64, y: i64, color: Rgba) {
        if color.a == 0 {
            return;
        }
        let Ok(x) = u32::try_from(x) else {
            return;
        };
        let Ok(y) = u32::try_from(y) else {
            return;
        };
        if x >= self.width || y >= self.height {
            return;
        }
        let Ok(row) = usize::try_from(y) else {
            return;
        };
        let Some(row_start) = row.checked_mul(self.stride) else {
            return;
        };
        let Ok(column) = usize::try_from(x) else {
            return;
        };
        let Some(offset) = column.checked_mul(BYTES_PER_PIXEL) else {
            return;
        };
        let Some(start) = row_start.checked_add(offset) else {
            return;
        };
        let Some(end) = start.checked_add(BYTES_PER_PIXEL) else {
            return;
        };
        if let Some(pixel) = self.pixels.get_mut(start..end) {
            blend_pixel(pixel, color);
        }
    }
}

/// Rasterize draw commands into a new `RGBA8` framebuffer.
///
/// Commands are painted in order on a transparent surface; each paint is
/// clipped and alpha-blended. A zero width or height yields an empty raster
/// and every command is clipped away, which is not an error.
///
/// # Errors
///
/// Returns [`OverlayError::Platform`] when the framebuffer cannot be
/// represented or allocated; see [`Raster::new`].
pub fn rasterize(
    commands: &[DrawCommand],
    width: u32,
    height: u32,
) -> Result<Raster, OverlayError> {
    let mut raster = Raster::new(width, height)?;
    for command in commands {
        raster.paint(command);
    }
    Ok(raster)
}

/// Clip `[start, end)` against `0..=extent`, returning the inner span.
fn clip_span(start: i64, end: i64, extent: u32) -> (i64, i64) {
    let limit = i64::from(extent);
    (start.clamp(0, limit), end.clamp(0, limit))
}

/// Clamp a layout coordinate into the finite range the clipper works in.
///
/// `NaN` becomes `0`; the infinities saturate at [`COORD_LIMIT`].
fn clip_input(value: f64) -> f64 {
    if value.is_nan() {
        return 0.0;
    }
    value.clamp(-COORD_LIMIT_F64, COORD_LIMIT_F64)
}

/// Convert a layout coordinate to a pixel index with floor semantics.
///
/// The result saturates to `±`[`COORD_LIMIT`] and `NaN` maps to `0`, so the
/// conversion never panics or wraps. Every integral `f64` below the limit is
/// converted exactly, using its bits and integer arithmetic only.
fn pixel_floor(value: f64) -> i64 {
    if value.is_nan() {
        return 0;
    }
    let limit = COORD_LIMIT_F64;
    if value <= -limit {
        return -COORD_LIMIT;
    }
    if value >= limit {
        return COORD_LIMIT;
    }
    integral_floor(value)
}

/// Ceiling of a layout coordinate, saturating like [`pixel_floor`].
///
/// `ceil(x) = -floor(-x)`, so the exact bit-level floor covers it too. The
/// clipped end of a segment is rounded up: floating-point clipping can land
/// a hair below the boundary pixel, and dropping it would shorten the line.
fn pixel_ceil(value: f64) -> i64 {
    pixel_floor(-value).saturating_neg()
}

/// Floor of a finite `f64` strictly inside `±COORD_LIMIT`.
///
/// An `f64` is `sign * 1.mantissa * 2^(exponent - bias)`; for an integral value
/// the integer is the significand shifted right by the fractional bit count.
fn integral_floor(value: f64) -> i64 {
    let floored = value.floor();
    let magnitude = floored.abs();
    let bits = magnitude.to_bits();
    let raw_exponent = (bits >> MANTISSA_BITS) & EXPONENT_MASK;
    if raw_exponent == 0 {
        // Subnormal: the magnitude is below one, so its floor is zero.
        return 0;
    }
    let exponent = saturating_i64(raw_exponent) - EXPONENT_BIAS;
    if exponent < 0 {
        return 0;
    }
    let significand = (bits & ((1_u64 << MANTISSA_BITS) - 1)) | (1_u64 << MANTISSA_BITS);
    let magnitude = saturating_i64(significand >> (MANTISSA_BITS - exponent));
    if floored < 0.0 {
        -magnitude
    } else {
        magnitude
    }
}

/// `u64` to `i64` for values that always fit; the default is unreachable.
fn saturating_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Clip a segment against `[0, max_x]` x `[0, max_y]` (Liang-Barsky).
///
/// Inputs are finite. Returns the clipped endpoints as continuous
/// coordinates, or `None` when the segment misses the rectangle.
fn clip_segment(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    max_x: f64,
    max_y: f64,
) -> Option<(f64, f64, f64, f64)> {
    let delta_x = x1 - x0;
    let delta_y = y1 - y0;
    let mut entry = 0.0_f64;
    let mut exit = 1.0_f64;
    for (direction, distance) in [
        (-delta_x, x0),
        (delta_x, max_x - x0),
        (-delta_y, y0),
        (delta_y, max_y - y0),
    ] {
        if direction.abs() <= f64::EPSILON {
            if distance < 0.0 {
                return None;
            }
        } else {
            let ratio = distance / direction;
            if direction < 0.0 {
                if ratio > exit {
                    return None;
                }
                if ratio > entry {
                    entry = ratio;
                }
            } else {
                if ratio < entry {
                    return None;
                }
                if ratio < exit {
                    exit = ratio;
                }
            }
        }
    }
    Some((
        entry.mul_add(delta_x, x0),
        entry.mul_add(delta_y, y0),
        exit.mul_add(delta_x, x0),
        exit.mul_add(delta_y, y0),
    ))
}

/// Blend `source` over one `RGBA8` pixel in place.
///
/// Every channel is a straight-alpha source-over composite:
/// `out = (src * src_a + dst * dst_a * (1 - src_a)) / out_a`, in 8-bit
/// fixed point with rounded division.
fn blend_pixel(pixel: &mut [u8], source: Rgba) {
    let destination_alpha = u32::from(pixel.get(3).copied().unwrap_or(0));
    let source_alpha = u32::from(source.a);
    let inverse = CHANNEL_MAX - source_alpha;
    let out_alpha = source_alpha + mul_255(destination_alpha, inverse);
    if out_alpha == 0 {
        return;
    }
    for (channel, source_channel) in pixel.iter_mut().take(3).zip([source.r, source.g, source.b]) {
        let destination = u32::from(*channel);
        let destination_term = mul_255(destination, destination_alpha) * inverse;
        let source_term = u32::from(source_channel) * source_alpha;
        let blended = div_round(source_term + destination_term, out_alpha);
        *channel = u8::try_from(blended).unwrap_or(u8::MAX);
    }
    if let Some(alpha) = pixel.get_mut(3) {
        *alpha = u8::try_from(out_alpha).unwrap_or(u8::MAX);
    }
}

/// Multiply two 8-bit channels, rounded: `round(a * b / 255)`.
///
/// Exact for every product of two channels through the shift identity
/// `x / 255 = (x + (x >> 8) + 1) >> 8`, which holds for all `x <= 65535`.
/// The identity is only exact below `2^16`, so a division by an arbitrary
/// alpha ([`div_round`]) is a plain checked division instead.
fn mul_255(a: u32, b: u32) -> u32 {
    let product = a * b;
    let rounded = product + (CHANNEL_MAX >> 1);
    (rounded + (rounded >> 8)) >> 8
}

/// `(numerator + denominator / 2) / denominator` for a nonzero denominator.
fn div_round(numerator: u32, denominator: u32) -> u32 {
    let half = denominator >> 1;
    numerator
        .saturating_add(half)
        .checked_div(denominator)
        .unwrap_or(0)
}

/// Edge-clipping cases shared by the paint and raster tests: each rect is
/// partially or fully outside an 8x6 surface and the expected value is the
/// number of pixels that survive clipping.
#[cfg(test)]
pub(crate) fn edge_clip_cases() -> [(Rect, u32); 5] {
    [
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
    ]
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::error::OverlayError;
    use phoenix_desktop_types::geometry::Rect;

    use super::{mul_255, pixel_floor, rasterize, Raster, COORD_LIMIT};
    use crate::render::{DrawCommand, Point, Rgba};
    use crate::text::width_px;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const WIDTH: u32 = 8;
    const HEIGHT: u32 = 6;

    const WHITE: Rgba = Rgba::new(255, 255, 255, 255);
    const CLEAR: Rgba = Rgba::new(0, 0, 0, 0);
    const BLUE: Rgba = Rgba::new(0, 0, 255, 255);
    const HALF_RED: Rgba = Rgba::new(255, 0, 0, 128);

    fn pixel(raster: &Raster, x: u32, y: u32) -> Result<Rgba, Box<dyn std::error::Error>> {
        raster
            .pixel(x, y)
            .ok_or_else(|| format!("pixel ({x}, {y}) lies outside the raster").into())
    }

    fn painted(raster: &Raster) -> Result<u32, Box<dyn std::error::Error>> {
        let mut count = 0_u32;
        for y in 0..raster.height() {
            for x in 0..raster.width() {
                if pixel(raster, x, y)?.a != 0 {
                    count += 1;
                }
            }
        }
        Ok(count)
    }

    #[test]
    fn a_filled_rect_paints_exactly_its_pixels() -> TestResult {
        let rect = Rect {
            x: 2,
            y: 1,
            width: 3,
            height: 2,
        };
        let raster = rasterize(
            &[DrawCommand::FillRect { rect, color: WHITE }],
            WIDTH,
            HEIGHT,
        )?;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let inside = (2..5).contains(&x) && (1..3).contains(&y);
                let expected = if inside { WHITE } else { CLEAR };
                assert_eq!(pixel(&raster, x, y)?, expected, "pixel ({x}, {y})");
            }
        }
        Ok(())
    }

    #[test]
    fn a_rect_partially_off_each_edge_is_clipped_not_dropped() -> TestResult {
        for (rect, expected) in super::super::edge_clip_cases() {
            let raster = rasterize(
                &[DrawCommand::FillRect { rect, color: WHITE }],
                WIDTH,
                HEIGHT,
            )?;
            assert_eq!(painted(&raster)?, expected, "rect {rect:?}");
        }
        Ok(())
    }

    #[test]
    fn a_stroke_lies_inside_its_rectangle_and_inward_by_its_width() -> TestResult {
        let rect = Rect {
            x: 1,
            y: 1,
            width: 10,
            height: 8,
        };
        let raster = rasterize(
            &[DrawCommand::StrokeRect {
                rect,
                color: WHITE,
                width_px: 2,
            }],
            12,
            10,
        )?;
        for (x, y) in [(1, 1), (10, 1), (1, 8), (10, 8), (5, 1), (1, 5)] {
            assert_eq!(pixel(&raster, x, y)?, WHITE, "edge pixel ({x}, {y})");
        }
        // Two pixels deep from every edge, and nothing deeper.
        assert_eq!(pixel(&raster, 2, 2)?, WHITE);
        assert_eq!(pixel(&raster, 3, 3)?, CLEAR);
        assert_eq!(pixel(&raster, 5, 5)?, CLEAR);
        assert_eq!(pixel(&raster, 9, 5)?, WHITE);
        assert_eq!(pixel(&raster, 5, 7)?, WHITE);
        assert_eq!(pixel(&raster, 5, 6)?, CLEAR);
        // Nothing leaks outside the rectangle.
        assert_eq!(pixel(&raster, 0, 0)?, CLEAR);
        assert_eq!(pixel(&raster, 11, 9)?, CLEAR);
        // A stroke at least half the rectangle wide fills it.
        let raster = rasterize(
            &[DrawCommand::StrokeRect {
                rect: Rect {
                    x: 2,
                    y: 2,
                    width: 4,
                    height: 4,
                },
                color: WHITE,
                width_px: 3,
            }],
            8,
            8,
        )?;
        assert_eq!(painted(&raster)?, 16);
        // A zero-width stroke paints nothing.
        let raster = rasterize(
            &[DrawCommand::StrokeRect {
                rect,
                color: WHITE,
                width_px: 0,
            }],
            12,
            10,
        )?;
        assert_eq!(painted(&raster)?, 0);
        Ok(())
    }

    #[test]
    fn a_line_from_outside_to_outside_is_clipped_to_the_raster() -> TestResult {
        let raster = rasterize(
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
            assert_eq!(pixel(&raster, x, 2)?, WHITE, "line pixel {x}");
        }
        assert_eq!(painted(&raster)?, WIDTH);
        // A diagonal crossing the whole surface paints only inside it.
        let raster = rasterize(
            &[DrawCommand::Line {
                from: Point { x: -5.0, y: -5.0 },
                to: Point { x: 13.0, y: 11.0 },
                color: WHITE,
                width_px: 1,
            }],
            WIDTH,
            HEIGHT,
        )?;
        let count = painted(&raster)?;
        assert!(count > 0 && count <= WIDTH * HEIGHT);
        // A three-pixel brush covers three rows across the full width.
        let raster = rasterize(
            &[DrawCommand::Line {
                from: Point { x: -1000.0, y: 2.0 },
                to: Point { x: 1000.0, y: 2.0 },
                color: WHITE,
                width_px: 3,
            }],
            WIDTH,
            HEIGHT,
        )?;
        assert_eq!(painted(&raster)?, 3 * WIDTH);
        Ok(())
    }

    #[test]
    fn a_circle_outline_stays_within_the_surface_and_near_its_radius() -> TestResult {
        let center = Point { x: 4.0, y: 3.0 };
        let raster = rasterize(
            &[DrawCommand::CircleOutline {
                center,
                radius_px: 2.0,
                color: WHITE,
                width_px: 1,
            }],
            WIDTH,
            HEIGHT,
        )?;
        let mut count = 0_u32;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if pixel(&raster, x, y)?.a == 0 {
                    continue;
                }
                count += 1;
                let distance = (f64::from(x) - center.x).hypot(f64::from(y) - center.y);
                assert!(
                    distance <= 2.0 + 1.5,
                    "pixel ({x}, {y}) is {distance} from the center"
                );
            }
        }
        assert!(count > 0);
        // A ring that cannot touch the surface paints nothing.
        let raster = rasterize(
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
        assert_eq!(painted(&raster)?, 0);
        // A huge radius is skipped by the distance bounds, not iterated.
        let raster = rasterize(
            &[DrawCommand::CircleOutline {
                center,
                radius_px: 1.0e300,
                color: WHITE,
                width_px: 2,
            }],
            WIDTH,
            HEIGHT,
        )?;
        assert_eq!(painted(&raster)?, 0);
        // A non-finite or negative radius paints nothing.
        for radius_px in [f64::NAN, f64::INFINITY, -4.0] {
            let raster = rasterize(
                &[DrawCommand::CircleOutline {
                    center,
                    radius_px,
                    color: WHITE,
                    width_px: 2,
                }],
                WIDTH,
                HEIGHT,
            )?;
            assert_eq!(painted(&raster)?, 0, "radius {radius_px}");
        }
        Ok(())
    }

    #[test]
    fn a_text_run_paints_inside_its_measured_width() -> TestResult {
        let origin = Point { x: 1.0, y: 1.0 };
        let text = "Hi 日";
        let raster = rasterize(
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
                if pixel(&raster, x, y)?.a == 0 {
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
        let raster = rasterize(
            &[DrawCommand::TextRun {
                origin,
                text: "Hi".into(),
                color: WHITE,
                size_px: 0,
            }],
            40,
            12,
        )?;
        assert_eq!(painted(&raster)?, 0);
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
        let raster = rasterize(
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
        assert_eq!(pixel(&raster, 1, 1)?, Rgba::new(200, 100, 50, 255));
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
        // Half-alpha red over opaque blue.
        let raster = rasterize(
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
        assert_eq!(pixel(&raster, 0, 0)?, Rgba::new(128, 0, 127, 255));
        // Two half-alpha white layers accumulate alpha instead of saturating.
        let half_white = Rgba::new(255, 255, 255, 128);
        let raster = rasterize(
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
        assert_eq!(pixel(&raster, 0, 0)?, Rgba::new(255, 255, 255, 192));
        // Half-alpha white over nothing keeps its color and half alpha.
        let raster = rasterize(
            &[DrawCommand::FillRect {
                rect: surface,
                color: half_white,
            }],
            2,
            2,
        )?;
        assert_eq!(pixel(&raster, 0, 0)?, half_white);
        // A fully transparent source leaves the destination untouched.
        let raster = rasterize(
            &[
                DrawCommand::FillRect {
                    rect: surface,
                    color: BLUE,
                },
                DrawCommand::FillRect {
                    rect: surface,
                    color: CLEAR,
                },
            ],
            2,
            2,
        )?;
        assert_eq!(pixel(&raster, 0, 0)?, BLUE);
        Ok(())
    }

    #[test]
    fn huge_coordinates_clip_without_panicking_or_wrapping() -> TestResult {
        // A rect spanning the whole i32/u32 range covers the surface.
        let raster = rasterize(
            &[DrawCommand::FillRect {
                rect: Rect {
                    x: i32::MIN,
                    y: i32::MIN,
                    width: u32::MAX,
                    height: u32::MAX,
                },
                color: WHITE,
            }],
            4,
            3,
        )?;
        assert_eq!(painted(&raster)?, 12);
        // A rect anchored at the far corner misses it entirely.
        let raster = rasterize(
            &[DrawCommand::FillRect {
                rect: Rect {
                    x: i32::MAX,
                    y: i32::MAX,
                    width: u32::MAX,
                    height: u32::MAX,
                },
                color: WHITE,
            }],
            4,
            3,
        )?;
        assert_eq!(painted(&raster)?, 0);
        // Extreme points, radii and text origins neither panic nor wrap.
        let raster = rasterize(
            &[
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
                        x: f64::MAX,
                        y: 0.0,
                    },
                    to: Point {
                        x: f64::MAX,
                        y: 10.0,
                    },
                    color: WHITE,
                    width_px: u32::MAX,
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
        // Every painted pixel is inside by construction; the point is that the
        // call returned and the buffer stayed addressable.
        for y in 0..3 {
            for x in 0..4 {
                let _ = pixel(&raster, x, y)?;
            }
        }
        Ok(())
    }

    #[test]
    fn zero_sized_rasters_hold_no_pixels_and_clip_everything() -> TestResult {
        let fill = DrawCommand::FillRect {
            rect: Rect {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            color: WHITE,
        };
        let raster = rasterize(std::slice::from_ref(&fill), 0, 0)?;
        assert_eq!(raster.width(), 0);
        assert_eq!(raster.height(), 0);
        assert_eq!(raster.stride(), 0);
        assert_eq!(raster.as_bytes().len(), 0);
        assert_eq!(raster.pixel(0, 0), None);
        let raster = rasterize(&[fill], 5, 0)?;
        assert_eq!(raster.width(), 5);
        assert_eq!(raster.stride(), 0);
        assert_eq!(raster.pixel(0, 0), None);
        Ok(())
    }

    #[test]
    fn an_unrepresentable_raster_size_is_a_typed_error() {
        assert!(matches!(
            Raster::new(u32::MAX, u32::MAX),
            Err(OverlayError::Platform(_))
        ));
    }

    #[test]
    fn a_small_raster_has_a_packed_rgba8_stride() -> TestResult {
        let raster = Raster::new(4, 3)?;
        assert_eq!(raster.stride(), 4 * 4);
        assert_eq!(raster.as_bytes().len(), 4 * 4 * 3);
        Ok(())
    }

    #[test]
    fn coordinates_convert_with_floor_semantics_and_saturation() {
        assert_eq!(pixel_floor(0.0), 0);
        assert_eq!(pixel_floor(1.5), 1);
        assert_eq!(pixel_floor(2.75), 2);
        assert_eq!(pixel_floor(-0.25), -1);
        assert_eq!(pixel_floor(-3.0), -3);
        assert_eq!(pixel_floor(1_048_575.75), 1_048_575);
        assert_eq!(pixel_floor(4_503_599_627_370_495.0), 4_503_599_627_370_495);
        assert_eq!(pixel_floor(1.0e300), COORD_LIMIT);
        assert_eq!(pixel_floor(-1.0e300), -COORD_LIMIT);
        assert_eq!(pixel_floor(f64::INFINITY), COORD_LIMIT);
        assert_eq!(pixel_floor(f64::NEG_INFINITY), -COORD_LIMIT);
        assert_eq!(pixel_floor(f64::NAN), 0);
    }

    #[test]
    fn the_channel_arithmetic_is_exact_at_its_bounds() {
        assert_eq!(mul_255(0, 128), 0);
        assert_eq!(mul_255(255, 255), 255);
        assert_eq!(mul_255(255, 128), 128);
        assert_eq!(mul_255(128, 127), 64);
        assert_eq!(mul_255(255, 1), 1);
        assert_eq!(mul_255(255, 0), 0);
    }
}
