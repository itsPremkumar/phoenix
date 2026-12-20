//! Monitor geometry and normalized <-> pixel coordinate mapping.

use serde::{Deserialize, Serialize};

use crate::error::DesktopError;

/// A pixel rectangle in virtual-desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge in pixels; may be negative on multi-monitor layouts.
    pub x: i32,
    /// Top edge in pixels; may be negative on multi-monitor layouts.
    pub y: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Rect {
    /// True when the rectangle covers at least one pixel.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    /// True when `(x, y)` lies inside the rectangle.
    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let x0 = i64::from(self.x);
        let y0 = i64::from(self.y);
        let x1 = x0 + i64::from(self.width);
        let y1 = y0 + i64::from(self.height);
        let px = i64::from(x);
        let py = i64::from(y);
        px >= x0 && px < x1 && py >= y0 && py < y1
    }
}

/// A point in normalized monitor space: `(0, 0)` is the top-left corner and
/// `(1, 1)` the bottom-right corner of the capture bounds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormPoint {
    /// Horizontal fraction.
    pub x: f64,
    /// Vertical fraction.
    pub y: f64,
}

impl NormPoint {
    /// Clamp both axes into `0.0..=1.0`.
    #[must_use]
    pub fn clamp(self) -> Self {
        Self {
            x: self.x.clamp(0.0, 1.0),
            y: self.y.clamp(0.0, 1.0),
        }
    }

    fn is_inside(self) -> bool {
        (0.0..=1.0).contains(&self.x) && (0.0..=1.0).contains(&self.y)
    }
}

/// One physical or virtual display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    /// Stable identifier reported by the driver (`DISPLAY1`, `\\.\DISPLAY1`).
    pub id: String,
    /// Bounds in virtual-desktop pixels.
    pub bounds: Rect,
    /// Device pixel ratio; `1.0` for an unscaled display.
    pub scale: f64,
}

/// Maps normalized coordinates to and from monitor pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct CoordinateMapper {
    monitors: Vec<MonitorInfo>,
}

impl CoordinateMapper {
    /// Build a mapper from the displays reported by a driver.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] when a monitor has an empty id,
    /// empty bounds, or a non-positive scale.
    pub fn new(monitors: Vec<MonitorInfo>) -> Result<Self, DesktopError> {
        for monitor in &monitors {
            if monitor.id.trim().is_empty() {
                return Err(DesktopError::InvalidInput("monitor id is empty".into()));
            }
            if !monitor.bounds.is_valid() {
                return Err(DesktopError::InvalidInput(format!(
                    "monitor `{}` has empty bounds",
                    monitor.id
                )));
            }
            if !monitor.scale.is_finite() || monitor.scale <= 0.0 {
                return Err(DesktopError::InvalidInput(format!(
                    "monitor `{}` has an invalid scale {}",
                    monitor.id, monitor.scale
                )));
            }
        }
        Ok(Self { monitors })
    }

    /// Bounds of one monitor, or of the first monitor when none is named.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] when no monitor is available or
    /// the named monitor does not exist.
    pub fn bounds(&self, monitor_id: Option<&str>) -> Result<Rect, DesktopError> {
        match monitor_id {
            None => self
                .monitors
                .first()
                .map(|monitor| monitor.bounds)
                .ok_or_else(|| DesktopError::InvalidInput("no monitors are available".into())),
            Some(id) => self
                .monitors
                .iter()
                .find(|monitor| monitor.id == id)
                .map(|monitor| monitor.bounds)
                .ok_or_else(|| DesktopError::InvalidInput(format!("unknown monitor `{id}`"))),
        }
    }

    /// Convert a normalized point inside `bounds` to an absolute pixel.
    ///
    /// This is a pure mapping; it does not depend on the registered monitors.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] for empty bounds, a point outside
    /// `0..=1`, or a coordinate that does not fit in a pixel.
    pub fn to_pixels(point: NormPoint, bounds: Rect) -> Result<(i32, i32), DesktopError> {
        if !bounds.is_valid() {
            return Err(DesktopError::InvalidInput(
                "capture bounds are empty".into(),
            ));
        }
        if !point.is_inside() {
            return Err(DesktopError::InvalidInput(format!(
                "point ({}, {}) is outside 0..=1",
                point.x, point.y
            )));
        }
        let x_offset = offset(point.x, bounds.width)?;
        let y_offset = offset(point.y, bounds.height)?;
        let x = bounds
            .x
            .checked_add(x_offset)
            .ok_or_else(|| DesktopError::InvalidInput("x coordinate overflows".into()))?;
        let y = bounds
            .y
            .checked_add(y_offset)
            .ok_or_else(|| DesktopError::InvalidInput("y coordinate overflows".into()))?;
        Ok((x, y))
    }

    /// Convert an absolute pixel inside `bounds` back to a normalized point.
    ///
    /// A pixel maps to the center of its cell, so it round-trips exactly with
    /// [`Self::to_pixels`]: `(pixel - origin + 0.5) / extent`.
    ///
    /// This is a pure mapping; it does not depend on the registered monitors.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] for empty bounds or a pixel
    /// outside them.
    pub fn to_norm(x: i32, y: i32, bounds: Rect) -> Result<NormPoint, DesktopError> {
        if !bounds.is_valid() {
            return Err(DesktopError::InvalidInput(
                "capture bounds are empty".into(),
            ));
        }
        if !bounds.contains(x, y) {
            return Err(DesktopError::InvalidInput(format!(
                "pixel ({x}, {y}) is outside the capture bounds"
            )));
        }
        Ok(NormPoint {
            x: (f64::from(x) - f64::from(bounds.x) + 0.5) / f64::from(bounds.width),
            y: (f64::from(y) - f64::from(bounds.y) + 0.5) / f64::from(bounds.height),
        })
    }
}

/// Map one normalized axis to the pixel that contains it.
///
/// The fraction addresses the pixel under it, and `1.0` addresses the last
/// pixel rather than the far edge, which lies outside the capture. Together
/// with the pixel-center inverse this makes the mapping round-trip exactly.
fn offset(fraction: f64, extent: u32) -> Result<i32, DesktopError> {
    let scaled = (fraction * f64::from(extent)).floor();
    let bounded = scaled.min(f64::from(extent.saturating_sub(1)));
    num_traits::ToPrimitive::to_i32(&bounded).ok_or_else(|| {
        DesktopError::InvalidInput(format!("offset {bounded} does not fit a pixel coordinate"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_round_trips_through_the_negative_origin_monitor(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mapper = CoordinateMapper::new(vec![MonitorInfo {
            id: "left".into(),
            bounds: Rect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
            scale: 1.0,
        }])?;
        let bounds = mapper.bounds(Some("left"))?;
        let point = NormPoint { x: 0.25, y: 0.75 };
        let (x, y) = CoordinateMapper::to_pixels(point, bounds)?;
        assert_eq!((x, y), (-1440, 810));
        let back = CoordinateMapper::to_norm(x, y, bounds)?;
        assert_eq!(CoordinateMapper::to_pixels(back, bounds)?, (x, y));
        assert!((back.x - point.x).abs() < 1.0 / f64::from(bounds.width));
        Ok(())
    }

    #[test]
    fn the_far_edge_maps_to_the_last_pixel_and_stays_inside(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let (x, y) = CoordinateMapper::to_pixels(NormPoint { x: 1.0, y: 1.0 }, bounds)?;
        assert_eq!((x, y), (1919, 1079));
        assert!(bounds.contains(x, y));
        Ok(())
    }

    #[test]
    fn near_one_fractions_stay_on_the_last_pixel() -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let (x, _) = CoordinateMapper::to_pixels(
            NormPoint {
                x: 0.999_999,
                y: 0.5,
            },
            bounds,
        )?;
        assert_eq!(x, 99);
        Ok(())
    }

    #[test]
    fn every_pixel_round_trips_exactly_on_an_odd_negative_rect(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: -100,
            y: 50,
            width: 37,
            height: 11,
        };
        let end_x = bounds
            .x
            .checked_add(i32::try_from(bounds.width)?)
            .ok_or("x range overflows")?;
        let end_y = bounds
            .y
            .checked_add(i32::try_from(bounds.height)?)
            .ok_or("y range overflows")?;
        for x in bounds.x..end_x {
            for y in bounds.y..end_y {
                let norm = CoordinateMapper::to_norm(x, y, bounds)?;
                assert_eq!(CoordinateMapper::to_pixels(norm, bounds)?, (x, y));
            }
        }
        Ok(())
    }

    #[test]
    fn a_coordinate_that_overflows_the_desktop_is_a_typed_error() {
        let bounds = Rect {
            x: i32::MAX - 5,
            y: 0,
            width: 100,
            height: 10,
        };
        let error = CoordinateMapper::to_pixels(NormPoint { x: 1.0, y: 0.5 }, bounds);
        assert!(matches!(error, Err(DesktopError::InvalidInput(_))));
    }

    #[test]
    fn portrait_monitors_with_a_display_gap_are_plain_rects(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mapper = CoordinateMapper::new(vec![
            MonitorInfo {
                id: "portrait".into(),
                bounds: Rect {
                    x: -1080,
                    y: 0,
                    width: 1080,
                    height: 1920,
                },
                scale: 1.0,
            },
            MonitorInfo {
                id: "primary".into(),
                bounds: Rect {
                    x: 100,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                scale: 2.0,
            },
        ])?;
        assert_eq!(mapper.bounds(Some("portrait"))?.width, 1080);
        assert_eq!(mapper.bounds(Some("primary"))?.x, 100);
        // Scale is display metadata only: bounds are already physical pixels,
        // so the mapping is identical whatever the scale.
        let (x, _) = CoordinateMapper::to_pixels(
            NormPoint { x: 1.0, y: 0.5 },
            mapper.bounds(Some("primary"))?,
        )?;
        assert_eq!(x, 2019);
        Ok(())
    }

    #[test]
    fn an_unknown_monitor_is_a_typed_error_and_not_a_silent_default(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mapper = CoordinateMapper::new(vec![])?;
        let error = mapper.bounds(Some("missing"));
        assert!(matches!(error, Err(DesktopError::InvalidInput(_))));
        Ok(())
    }

    #[test]
    fn out_of_bounds_points_are_refused_not_clamped() -> Result<(), Box<dyn std::error::Error>> {
        let mapper = CoordinateMapper::new(vec![MonitorInfo {
            id: "m".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            scale: 1.0,
        }])?;
        let bounds = mapper.bounds(Some("m"))?;
        assert!(CoordinateMapper::to_pixels(NormPoint { x: 1.5, y: 0.5 }, bounds).is_err());
        Ok(())
    }
}
