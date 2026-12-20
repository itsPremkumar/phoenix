//! Inverse mapping from a cropped model image back to its source capture.

use phoenix_desktop_types::{CoordinateMapper, DesktopError, NormPoint, Rect};

use crate::error::GroundingError;
use crate::model::NormRect;

/// A crop of one observation, used to map model coordinates back.
///
/// The crop and the source are both in virtual-desktop pixels. The crop must
/// lie inside the source; an empty or misplaced crop is refused rather than
/// clamped. Mapping reuses [`CoordinateMapper`], so the pixel-center
/// convention documented there is identical in both directions: a fraction
/// addresses the pixel under it, `1.0` addresses the last pixel, and a pixel
/// maps back to the center of its cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropTransform {
    source: Rect,
    crop: Rect,
}

impl CropTransform {
    /// Bind a crop to the observation it was cut from.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::InvalidCrop`] when either rectangle is empty
    /// or the crop does not lie entirely inside the source.
    pub fn new(source: Rect, crop: Rect) -> Result<Self, GroundingError> {
        if !source.is_valid() {
            return Err(GroundingError::InvalidCrop {
                source_bounds: source,
                roi: crop,
                reason: "the source bounds are empty".into(),
            });
        }
        if !crop.is_valid() {
            return Err(GroundingError::InvalidCrop {
                source_bounds: source,
                roi: crop,
                reason: "the region of interest is empty".into(),
            });
        }
        let source_right = i64::from(source.x) + i64::from(source.width);
        let source_bottom = i64::from(source.y) + i64::from(source.height);
        let crop_right = i64::from(crop.x) + i64::from(crop.width);
        let crop_bottom = i64::from(crop.y) + i64::from(crop.height);
        if i64::from(crop.x) < i64::from(source.x)
            || i64::from(crop.y) < i64::from(source.y)
            || crop_right > source_right
            || crop_bottom > source_bottom
        {
            return Err(GroundingError::InvalidCrop {
                source_bounds: source,
                roi: crop,
                reason: "the region of interest extends past the source".into(),
            });
        }
        Ok(Self { source, crop })
    }

    /// The observation bounds this transform maps into.
    #[must_use]
    pub fn source(&self) -> Rect {
        self.source
    }

    /// The cropped region the model saw.
    #[must_use]
    pub fn crop(&self) -> Rect {
        self.crop
    }

    /// Map a point normalized to the crop back to source-normalized space.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::InvalidPoint`] when the point is not finite
    /// or outside `0..=1`, and [`GroundingError::Desktop`] when a mapped
    /// coordinate does not fit the pixel or normalized type.
    pub fn to_source(self, point: NormPoint) -> Result<NormPoint, GroundingError> {
        if !(0.0..=1.0).contains(&point.x) || !(0.0..=1.0).contains(&point.y) {
            return Err(GroundingError::InvalidPoint {
                x: point.x,
                y: point.y,
            });
        }
        let (x, y) = CoordinateMapper::to_pixels(point, self.crop)?;
        Ok(CoordinateMapper::to_norm(x, y, self.source)?)
    }

    /// Map a normalized box to a pixel rectangle in source space.
    ///
    /// The far edges use the same last-pixel convention as the point mapping,
    /// so a full `0..=1` box covers exactly the crop.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::InvalidBounds`] for an empty, non-finite or
    /// out-of-range box, and [`GroundingError::Desktop`] when a mapped
    /// coordinate does not fit a pixel.
    pub fn bounds_to_source(self, bounds: NormRect) -> Result<Rect, GroundingError> {
        if !bounds.is_valid() {
            return Err(GroundingError::InvalidBounds {
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
            });
        }
        let (left, top) = CoordinateMapper::to_pixels(
            NormPoint {
                x: bounds.x,
                y: bounds.y,
            },
            self.crop,
        )?;
        let (right, bottom) = CoordinateMapper::to_pixels(
            NormPoint {
                x: bounds.x + bounds.width,
                y: bounds.y + bounds.height,
            },
            self.crop,
        )?;
        let width = u32::try_from(i64::from(right) - i64::from(left) + 1).map_err(|_| {
            GroundingError::Desktop(DesktopError::InvalidInput(
                "mapped bounds width does not fit a pixel extent".into(),
            ))
        })?;
        let height = u32::try_from(i64::from(bottom) - i64::from(top) + 1).map_err(|_| {
            GroundingError::Desktop(DesktopError::InvalidInput(
                "mapped bounds height does not fit a pixel extent".into(),
            ))
        })?;
        Ok(Rect {
            x: left,
            y: top,
            width,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{CoordinateMapper, NormPoint, Rect};

    use super::CropTransform;
    use crate::error::GroundingError;
    use crate::model::NormRect;

    #[test]
    fn point_mapping_uses_the_documented_pixel_center_convention(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
        };
        let transform = CropTransform::new(bounds, bounds)?;
        let mapped = transform.to_source(NormPoint { x: 0.5, y: 0.5 })?;
        assert!((mapped.x - 0.505).abs() < 1e-12);
        assert!((mapped.y - 0.51).abs() < 1e-12);
        Ok(())
    }

    #[test]
    fn the_far_edge_maps_to_the_last_pixel_of_the_crop() -> Result<(), Box<dyn std::error::Error>> {
        let source = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let crop = Rect {
            x: 10,
            y: 20,
            width: 4,
            height: 4,
        };
        let transform = CropTransform::new(source, crop)?;
        let mapped = transform.to_source(NormPoint { x: 1.0, y: 1.0 })?;
        assert!((mapped.x - 0.135).abs() < 1e-12);
        assert!((mapped.y - 0.235).abs() < 1e-12);
        Ok(())
    }

    #[test]
    fn every_crop_pixel_round_trips_through_the_inverse_transform(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let source = Rect {
            x: -7,
            y: 3,
            width: 37,
            height: 11,
        };
        let crop = Rect {
            x: -2,
            y: 5,
            width: 17,
            height: 5,
        };
        let transform = CropTransform::new(source, crop)?;
        let end_x = crop.x + i32::try_from(crop.width)?;
        let end_y = crop.y + i32::try_from(crop.height)?;
        for x in crop.x..end_x {
            for y in crop.y..end_y {
                let in_crop = CoordinateMapper::to_norm(x, y, crop)?;
                let mapped = transform.to_source(in_crop)?;
                assert_eq!(CoordinateMapper::to_pixels(mapped, source)?, (x, y));
            }
        }
        Ok(())
    }

    #[test]
    fn a_full_normalized_box_maps_to_exactly_the_crop() -> Result<(), Box<dyn std::error::Error>> {
        let source = Rect {
            x: -7,
            y: 3,
            width: 37,
            height: 11,
        };
        let crop = Rect {
            x: -2,
            y: 5,
            width: 17,
            height: 5,
        };
        let transform = CropTransform::new(source, crop)?;
        let bounds = transform.bounds_to_source(NormRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        })?;
        assert_eq!(bounds, crop);
        Ok(())
    }

    #[test]
    fn an_out_of_range_point_is_refused_not_clamped() -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let transform = CropTransform::new(bounds, bounds)?;
        let error = transform.to_source(NormPoint { x: -0.1, y: 0.5 });
        assert!(matches!(error, Err(GroundingError::InvalidPoint { .. })));
        Ok(())
    }

    #[test]
    fn a_crop_that_does_not_fit_the_source_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let source = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let outside = Rect {
            x: 90,
            y: 10,
            width: 20,
            height: 10,
        };
        let error = CropTransform::new(source, outside)
            .err()
            .ok_or("expected the misplaced crop to be refused")?;
        assert!(matches!(
            error,
            GroundingError::InvalidCrop { reason, .. } if reason.contains("past the source")
        ));
        let empty = Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        };
        let error = CropTransform::new(source, empty)
            .err()
            .ok_or("expected the empty crop to be refused")?;
        assert!(matches!(error, GroundingError::InvalidCrop { .. }));
        Ok(())
    }
}
