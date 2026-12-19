//! Deterministic image snapshots.
//!
//! [`SnapshotStore`] is the single snapshot comparator of the rust frontend:
//! it owns the golden directory, the comparison tolerance and the on-failure
//! artifacts (`.new.png` and `.diff.png`). `egui_kittest`'s own snapshot
//! writer is deliberately unused.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};

use egui::ColorImage;
use image::{Rgba, RgbaImage};
use ui_core::config::VerificationConfig;

/// Color painted into diff images where the capture does not match.
const DIFF_MARKER: [u8; 4] = [255, 0, 255, 255];

/// Outcome of comparing one capture with its golden image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotResult {
    /// The capture matched, or the golden image was just created from it.
    Matched,
    /// The capture differs from the golden image.
    Differs {
        /// Number of pixels that failed comparison.
        failed_pixels: usize,
        /// Diff image written next to the golden.
        diff_path: PathBuf,
    },
}

/// Errors produced while reading, comparing or writing snapshots.
#[derive(Debug)]
pub enum SnapshotError {
    /// The snapshot name is empty, absolute, or escapes the snapshot dir.
    InvalidName {
        /// The rejected name.
        name: String,
    },
    /// The configured threshold is not a finite, non-negative color distance.
    InvalidThreshold {
        /// The rejected threshold.
        value: f64,
    },
    /// A color image has dimensions that cannot be encoded as a PNG.
    InvalidImageSize {
        /// Image width in pixels.
        width: usize,
        /// Image height in pixels.
        height: usize,
    },
    /// A snapshot file could not be read or written.
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// A snapshot image could not be decoded or encoded.
    Image {
        /// Path that failed.
        path: PathBuf,
        /// Underlying image error.
        source: image::ImageError,
    },
}

/// Golden-image store configured by `[verification]`.
#[derive(Debug, Clone)]
pub struct SnapshotStore {
    snapshot_dir: PathBuf,
    threshold: f64,
    max_failed_pixels: usize,
}

impl SnapshotStore {
    /// Creates a store from the verification configuration.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError::InvalidThreshold`] when `snapshot_threshold`
    /// is not a finite, non-negative color distance.
    pub fn new(config: &VerificationConfig) -> Result<Self, SnapshotError> {
        if !config.snapshot_threshold.is_finite() || config.snapshot_threshold < 0.0 {
            return Err(SnapshotError::InvalidThreshold {
                value: config.snapshot_threshold,
            });
        }
        Ok(Self {
            snapshot_dir: PathBuf::from(&config.snapshot_dir),
            threshold: config.snapshot_threshold,
            max_failed_pixels: usize::try_from(config.snapshot_max_failed_pixels)
                .unwrap_or(usize::MAX),
        })
    }

    /// Golden image path for `name`.
    #[must_use]
    pub fn golden_path(&self, name: &str) -> PathBuf {
        self.snapshot_dir.join(format!("{name}.png"))
    }

    /// Compares `image` with the golden image for `name`.
    ///
    /// A pixel fails when the weighted squared YIQ color distance between the
    /// two pixels exceeds `snapshot_threshold` - the same per-pixel metric
    /// `egui_kittest` uses - and the capture differs when more than
    /// `snapshot_max_failed_pixels` pixels fail. A missing golden is written
    /// from `image` and reported as [`SnapshotResult::Matched`]. On difference
    /// the capture is written next to the golden as `.new.png` and a marked
    /// diff as `.diff.png`.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError::InvalidName`] for names that are empty,
    /// absolute, drive-prefixed or contain `..`, and [`SnapshotError::Io`] or
    /// [`SnapshotError::Image`] when a file cannot be read, decoded, encoded
    /// or written.
    pub fn compare(&self, name: &str, image: &ColorImage) -> Result<SnapshotResult, SnapshotError> {
        if !is_valid_name(name) {
            return Err(SnapshotError::InvalidName {
                name: name.to_owned(),
            });
        }
        let capture = to_rgba_image(image)?;
        let golden_path = self.golden_path(name);
        if !golden_path.exists() {
            write_image(&golden_path, &capture)?;
            return Ok(SnapshotResult::Matched);
        }
        let golden = image::open(&golden_path)
            .map_err(|source| SnapshotError::Image {
                path: golden_path.clone(),
                source,
            })?
            .to_rgba8();
        let comparison = compare_images(&golden, &capture, self.threshold);
        if comparison.failed_pixels <= self.max_failed_pixels {
            return Ok(SnapshotResult::Matched);
        }
        write_image(&with_suffix(&golden_path, "new"), &capture)?;
        let diff_path = with_suffix(&golden_path, "diff");
        write_image(&diff_path, &comparison.diff)?;
        Ok(SnapshotResult::Differs {
            failed_pixels: comparison.failed_pixels,
            diff_path,
        })
    }
}

/// Writes a capture as a PNG, creating parent directories.
///
/// # Errors
///
/// Returns [`SnapshotError::Io`] or [`SnapshotError::Image`] when the file
/// cannot be written or encoded.
pub fn write_png(path: &Path, image: &ColorImage) -> Result<(), SnapshotError> {
    let rgba = to_rgba_image(image)?;
    write_image(path, &rgba)
}

/// Whether `name` is a relative path without parent traversal or a Windows
/// drive prefix.
fn is_valid_name(name: &str) -> bool {
    let path = Path::new(name);
    !name.trim().is_empty()
        && !path.is_absolute()
        && !path
            .components()
            .any(|component| matches!(component, Component::Prefix(_) | Component::ParentDir))
}

/// Replaces the extension of `path` with `suffix`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    path.with_extension(format!("{suffix}.png"))
}

/// Converts an egui image into unmultiplied RGBA.
fn to_rgba_image(image: &ColorImage) -> Result<RgbaImage, SnapshotError> {
    let width = image.width();
    let height = image.height();
    let encoded_width = u32::try_from(width).map_err(|_| invalid_size(width, height))?;
    let encoded_height = u32::try_from(height).map_err(|_| invalid_size(width, height))?;
    let mut buffer = Vec::with_capacity(image.pixels().len() * 4);
    for pixel in image.pixels() {
        buffer.extend_from_slice(&pixel.to_srgba_unmultiplied());
    }
    RgbaImage::from_raw(encoded_width, encoded_height, buffer)
        .ok_or_else(|| invalid_size(width, height))
}

/// Error for dimensions that cannot be encoded as a PNG.
fn invalid_size(width: usize, height: usize) -> SnapshotError {
    SnapshotError::InvalidImageSize { width, height }
}

/// Writes an RGBA image, creating its parent directory when needed.
fn write_image(path: &Path, image: &RgbaImage) -> Result<(), SnapshotError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| SnapshotError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    image.save(path).map_err(|source| SnapshotError::Image {
        path: path.to_path_buf(),
        source,
    })
}

/// Comparison output for one capture.
struct Comparison {
    failed_pixels: usize,
    diff: RgbaImage,
}

/// Compares two images over the union of their bounds.
fn compare_images(golden: &RgbaImage, capture: &RgbaImage, threshold: f64) -> Comparison {
    let width = golden.width().max(capture.width());
    let height = golden.height().max(capture.height());
    let mut diff = RgbaImage::new(width, height);
    let mut failed_pixels = 0;
    for y in 0..height {
        for x in 0..width {
            match (pixel(golden, x, y), pixel(capture, x, y)) {
                (Some(golden_pixel), Some(capture_pixel))
                    if pixels_match(*golden_pixel, *capture_pixel, threshold) =>
                {
                    diff.put_pixel(x, y, *golden_pixel);
                }
                _ => {
                    failed_pixels += 1;
                    diff.put_pixel(x, y, Rgba::from(DIFF_MARKER));
                }
            }
        }
    }
    Comparison {
        failed_pixels,
        diff,
    }
}

/// Pixel at `x`, `y` when it exists.
fn pixel(image: &RgbaImage, x: u32, y: u32) -> Option<&Rgba<u8>> {
    if x < image.width() && y < image.height() {
        Some(image.get_pixel(x, y))
    } else {
        None
    }
}

/// One pixel in the YIQ color space used by the egui snapshot ecosystem.
struct Yiq {
    y: f64,
    i: f64,
    q: f64,
}

impl Yiq {
    /// Converts an RGBA pixel to YIQ, ignoring alpha.
    ///
    /// Captures are opaque UI renders, so alpha carries no information that
    /// the color channels do not.
    fn from_rgba(pixel: Rgba<u8>) -> Self {
        let red = f64::from(pixel[0]);
        let green = f64::from(pixel[1]);
        let blue = f64::from(pixel[2]);
        Self {
            y: 0.298_895_31_f64.mul_add(red, 0.586_622_47_f64.mul_add(green, 0.114_482_23 * blue)),
            i: 0.595_977_99_f64
                .mul_add(red, (-0.274_171_6_f64).mul_add(green, -0.321_801_89 * blue)),
            q: 0.211_470_19_f64
                .mul_add(red, (-0.522_617_11_f64).mul_add(green, 0.311_146_94 * blue)),
        }
    }

    /// Weighted squared distance, the metric `dify` compares to the threshold.
    fn squared_distance(&self, other: &Self) -> f64 {
        let luminance = self.y - other.y;
        let hue = self.i - other.i;
        let saturation = self.q - other.q;
        0.5053_f64.mul_add(
            luminance * luminance,
            0.299_f64.mul_add(hue * hue, 0.1957 * saturation * saturation),
        )
    }
}

/// Whether two pixels are within the configured YIQ color distance.
fn pixels_match(golden: Rgba<u8>, capture: Rgba<u8>, threshold: f64) -> bool {
    Yiq::from_rgba(golden).squared_distance(&Yiq::from_rgba(capture)) <= threshold
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName { name } => {
                write!(formatter, "invalid snapshot name `{name}`")
            }
            Self::InvalidThreshold { value } => {
                write!(
                    formatter,
                    "snapshot threshold `{value}` must be a finite non-negative color distance"
                )
            }
            Self::InvalidImageSize { width, height } => {
                write!(
                    formatter,
                    "image size {width}x{height} cannot be encoded as RGBA"
                )
            }
            Self::Io { path, source } => {
                write!(
                    formatter,
                    "snapshot file `{}` failed: {source}",
                    path.display()
                )
            }
            Self::Image { path, source } => {
                write!(
                    formatter,
                    "snapshot image `{}` failed: {source}",
                    path.display()
                )
            }
        }
    }
}

impl Error for SnapshotError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Image { source, .. } => Some(source),
            Self::InvalidName { .. }
            | Self::InvalidThreshold { .. }
            | Self::InvalidImageSize { .. } => None,
        }
    }
}
