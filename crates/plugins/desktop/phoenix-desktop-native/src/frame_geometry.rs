//! Pure geometry shared by native desktop frame capture backends.

/// Dimensions scaled down to fit `max_size`, never upscaled.
#[must_use]
pub(crate) fn fit_dimensions(width: u32, height: u32, max_size: (u32, u32)) -> (u32, u32) {
    let (max_width, max_height) = max_size;
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    if width > max_width {
        let scaled = u64::from(height)
            .checked_mul(u64::from(max_width))
            .and_then(|pixels| pixels.checked_div(u64::from(width)));
        let height = scaled
            .and_then(|pixels| u32::try_from(pixels).ok())
            .unwrap_or(1)
            .max(1);
        (max_width, height)
    } else {
        let scaled = u64::from(width)
            .checked_mul(u64::from(max_height))
            .and_then(|pixels| pixels.checked_div(u64::from(height)));
        let width = scaled
            .and_then(|pixels| u32::try_from(pixels).ok())
            .unwrap_or(1)
            .max(1);
        (width, max_height)
    }
}

#[cfg(test)]
mod tests {
    use super::fit_dimensions;

    #[test]
    fn fitting_preserves_aspect_ratio_and_never_upscales() {
        assert_eq!(fit_dimensions(640, 480, (800, 600)), (640, 480));
        assert_eq!(fit_dimensions(1920, 1080, (800, 600)), (800, 450));
        assert_eq!(fit_dimensions(640, 480, (320, 600)), (320, 240));
        assert_eq!(fit_dimensions(100, 1000, (100, 100)), (10, 100));
    }
}
