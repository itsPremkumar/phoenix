//! Cross-Platform Connectors Interface and Concrete Implementations.

pub mod connector;
pub mod feishu;
pub mod github;
pub mod local_files;

pub use connector::*;
pub use feishu::*;
pub use github::*;
pub use local_files::*;
