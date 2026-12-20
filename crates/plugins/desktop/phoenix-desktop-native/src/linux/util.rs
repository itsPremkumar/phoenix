//! Small pure helpers shared by the X11 modules.
//!
//! Everything here works on plain contract values and is tested on every
//! host: rectangle validation against the X screen and the X11 request
//! coordinate ranges, and property decoding.

use phoenix_desktop_types::{DesktopError, Rect};

/// A rectangle converted to the X11 request coordinate ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Region {
    /// Left edge, in X11 coordinates.
    pub(crate) x: i16,
    /// Top edge, in X11 coordinates.
    pub(crate) y: i16,
    /// Width in pixels.
    pub(crate) width: u16,
    /// Height in pixels.
    pub(crate) height: u16,
}

impl Region {
    /// Fit `bounds` into `screen` and the X11 coordinate ranges.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::InvalidInput`] when the bounds are empty, lie
    /// outside the screen or do not fit the X11 request fields.
    pub(crate) fn new(bounds: Rect, screen: Rect) -> Result<Self, DesktopError> {
        if !bounds.is_valid() {
            return Err(DesktopError::InvalidInput(format!(
                "bounds ({}, {}) {}x{} are empty",
                bounds.x, bounds.y, bounds.width, bounds.height
            )));
        }
        if !within(bounds, screen) {
            return Err(DesktopError::InvalidInput(format!(
                "bounds ({}, {}) {}x{} lie outside the {}x{} X screen",
                bounds.x, bounds.y, bounds.width, bounds.height, screen.width, screen.height
            )));
        }
        let x = i16::try_from(bounds.x).map_err(|_| {
            DesktopError::InvalidInput(format!(
                "x {} is outside the X11 coordinate range",
                bounds.x
            ))
        })?;
        let y = i16::try_from(bounds.y).map_err(|_| {
            DesktopError::InvalidInput(format!(
                "y {} is outside the X11 coordinate range",
                bounds.y
            ))
        })?;
        let width = u16::try_from(bounds.width).map_err(|_| {
            DesktopError::InvalidInput(format!(
                "width {} is outside the X11 coordinate range",
                bounds.width
            ))
        })?;
        let height = u16::try_from(bounds.height).map_err(|_| {
            DesktopError::InvalidInput(format!(
                "height {} is outside the X11 coordinate range",
                bounds.height
            ))
        })?;
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}

/// True when `inner` lies inside `outer`.
fn within(inner: Rect, outer: Rect) -> bool {
    let inner_left = i64::from(inner.x);
    let inner_top = i64::from(inner.y);
    let inner_right = inner_left + i64::from(inner.width);
    let inner_bottom = inner_top + i64::from(inner.height);
    let outer_left = i64::from(outer.x);
    let outer_top = i64::from(outer.y);
    let outer_right = outer_left + i64::from(outer.width);
    let outer_bottom = outer_top + i64::from(outer.height);
    inner_left >= outer_left
        && inner_top >= outer_top
        && inner_right <= outer_right
        && inner_bottom <= outer_bottom
}

/// The first 32-bit value of a property payload, in the server byte order.
///
/// X11 property data uses the connection's byte order, which is the native
/// order of this build's connections.
#[must_use]
pub(crate) fn first_u32(bytes: &[u8]) -> Option<u32> {
    let chunk = bytes.get(..4)?;
    match <[u8; 4]>::try_from(chunk) {
        Ok(array) => Some(u32::from_ne_bytes(array)),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{DesktopError, Rect};

    use super::{first_u32, Region};

    fn screen() -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn a_region_inside_the_screen_converts() -> Result<(), DesktopError> {
        let region = Region::new(
            Rect {
                x: 100,
                y: 50,
                width: 800,
                height: 600,
            },
            screen(),
        )?;
        assert_eq!((region.x, region.y), (100, 50));
        assert_eq!((region.width, region.height), (800, 600));
        Ok(())
    }

    #[test]
    fn an_empty_region_is_refused() {
        let empty = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        };
        assert!(matches!(
            Region::new(empty, screen()),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    #[test]
    fn a_region_outside_the_screen_is_refused() {
        let outside = Rect {
            x: 1900,
            y: 0,
            width: 100,
            height: 10,
        };
        assert!(matches!(
            Region::new(outside, screen()),
            Err(DesktopError::InvalidInput(_))
        ));
        let negative = Rect {
            x: -10,
            y: 0,
            width: 10,
            height: 10,
        };
        assert!(matches!(
            Region::new(negative, screen()),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    #[test]
    fn a_region_too_wide_for_the_request_fields_is_refused() {
        let wide = Rect {
            x: 0,
            y: 0,
            width: 70_000,
            height: 10,
        };
        let big_screen = Rect {
            x: 0,
            y: 0,
            width: 100_000,
            height: 100_000,
        };
        assert!(matches!(
            Region::new(wide, big_screen),
            Err(DesktopError::InvalidInput(_))
        ));
    }

    #[test]
    fn the_first_property_value_is_read_in_native_order() {
        let value = 0x1234_5678_u32;
        assert_eq!(first_u32(&value.to_ne_bytes()), Some(value));
        assert_eq!(first_u32(&[1, 2, 3]), None);
        assert_eq!(first_u32(&[]), None);
    }
}
