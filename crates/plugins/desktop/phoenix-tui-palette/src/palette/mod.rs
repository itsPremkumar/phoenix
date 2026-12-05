mod ids;
mod rgb;

#[cfg(feature = "ratatui")]
mod adapt;
#[cfg(feature = "ratatui")]
mod config_shim;
#[cfg(feature = "ratatui")]
mod contrast;
#[cfg(feature = "ratatui")]
mod detect;
#[cfg(feature = "ratatui")]
pub mod grammar;
#[cfg(feature = "ratatui")]
pub mod osc11;
#[cfg(feature = "ratatui")]
mod themes;
#[cfg(feature = "ratatui")]
mod tokens;
#[cfg(feature = "ratatui")]
mod user_theme;

#[cfg(all(test, feature = "ratatui"))]
mod tests;

pub use ids::*;
pub use rgb::*;

#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use adapt::*;
#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use contrast::*;
#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use detect::*;
#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use grammar::{chrome_style, ChromeInk, SemanticFamily};
#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use osc11::*;
#[cfg(feature = "ratatui")]
#[allow(unused_imports)]
pub use themes::*;
#[cfg(feature = "ratatui")]
pub use tokens::*;
#[cfg(feature = "ratatui")]
pub use user_theme::*;
