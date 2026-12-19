//! Snapshot store tests.
//!
//! Every test writes into its own temporary directory, so no golden image is
//! committed or shared between runs.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Color32, ColorImage};
use ui_core::config::UiConfig;
use ui_verify::snapshot::{SnapshotResult, SnapshotStore};

fn temp_dir(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "phoenix-snapshot-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

fn store(
    directory: &Path,
    threshold: f64,
    max_failed_pixels: u64,
) -> Result<SnapshotStore, Box<dyn Error>> {
    let mut config = UiConfig::defaults()?.verification;
    config.snapshot_dir = directory.to_string_lossy().into_owned();
    config.snapshot_threshold = threshold;
    config.snapshot_max_failed_pixels = max_failed_pixels;
    let store = SnapshotStore::new(&config)?;
    Ok(store)
}

#[test]
fn first_capture_writes_golden_and_matches() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("first")?;
    let store = store(&directory, 0.0, 0)?;
    let image = ColorImage::filled([2, 2], Color32::RED);
    assert_eq!(store.compare("shell", &image)?, SnapshotResult::Matched);
    assert!(directory.join("shell.png").exists());
    assert_eq!(store.compare("shell", &image)?, SnapshotResult::Matched);
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}

#[test]
fn changed_image_reports_diff_pixels() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("changed")?;
    let store = store(&directory, 0.0, 0)?;
    let golden = ColorImage::filled([2, 1], Color32::RED);
    assert_eq!(store.compare("shell", &golden)?, SnapshotResult::Matched);
    let changed = ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 0, 255, 255]);
    let SnapshotResult::Differs {
        failed_pixels,
        diff_path,
    } = store.compare("shell", &changed)?
    else {
        return Err("expected the changed capture to differ".into());
    };
    assert_eq!(failed_pixels, 1);
    assert!(diff_path.exists());
    assert!(directory.join("shell.new.png").exists());
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}

#[test]
fn full_color_swap_fails_at_shipped_threshold() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("swap")?;
    let store = store(&directory, 0.6, 0)?;
    let golden = ColorImage::filled([1, 1], Color32::from_rgb(255, 0, 0));
    assert_eq!(store.compare("shell", &golden)?, SnapshotResult::Matched);
    let swapped = ColorImage::filled([1, 1], Color32::from_rgb(0, 255, 0));
    let SnapshotResult::Differs { failed_pixels, .. } = store.compare("shell", &swapped)? else {
        return Err("expected the red-to-green swap to differ".into());
    };
    assert_eq!(failed_pixels, 1);
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}

#[test]
fn anti_aliasing_change_passes_at_shipped_threshold() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("antialias")?;
    let store = store(&directory, 0.6, 0)?;
    let golden = ColorImage::filled([1, 1], Color32::from_rgb(255, 0, 0));
    assert_eq!(store.compare("shell", &golden)?, SnapshotResult::Matched);
    let one_off = ColorImage::filled([1, 1], Color32::from_rgb(254, 0, 0));
    assert_eq!(store.compare("shell", &one_off)?, SnapshotResult::Matched);
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}

#[test]
fn names_outside_the_snapshot_dir_are_rejected() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("names")?;
    let store = store(&directory, 0.0, 0)?;
    let image = ColorImage::filled([1, 1], Color32::RED);
    for name in ["", "../escape", "nested/../../escape"] {
        assert!(
            store.compare(name, &image).is_err(),
            "`{name}` should be rejected"
        );
    }
    #[cfg(windows)]
    assert!(
        store.compare("C:drive-relative", &image).is_err(),
        "drive-relative names should be rejected"
    );
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}

#[test]
fn failed_pixel_budget_is_honored() -> Result<(), Box<dyn Error>> {
    let directory = temp_dir("budget")?;
    let store = store(&directory, 0.0, 1)?;
    let golden = ColorImage::filled([2, 1], Color32::RED);
    assert_eq!(store.compare("shell", &golden)?, SnapshotResult::Matched);
    let one_changed = ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 0, 255, 255]);
    assert_eq!(
        store.compare("shell", &one_changed)?,
        SnapshotResult::Matched
    );
    std::fs::remove_dir_all(&directory)?;
    Ok(())
}
