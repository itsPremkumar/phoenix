//! Window option mapping tests for the Phoenix shell.

use ui_app::window::WindowOptions;
use ui_core::config::{ConfigError, UiConfig};

#[test]
fn window_options_follow_config() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    let options = WindowOptions::from_config(&config);
    let size = options.viewport.inner_size;
    assert_eq!(
        size.map(|size| (f64::from(size.x), f64::from(size.y))),
        Some((
            f64::from(config.window.width),
            f64::from(config.window.height)
        ))
    );
    let min = options.viewport.min_inner_size;
    assert_eq!(
        min.map(|size| (f64::from(size.x), f64::from(size.y))),
        Some((
            f64::from(config.window.min_width),
            f64::from(config.window.min_height)
        ))
    );
    assert_eq!(
        options.viewport.title.as_deref(),
        Some(config.window.title.as_str())
    );
    assert_eq!(options.viewport.resizable, Some(config.window.resizable));
    assert_eq!(
        options.viewport.decorations,
        Some(config.window.decorations)
    );
    Ok(())
}
