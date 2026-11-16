pub(crate) mod docx;
mod input;
pub(crate) mod pdf;
pub(crate) mod pptx;
mod schema;
mod tool;
pub(crate) mod xlsx;

pub use tool::GenerateDocumentTool;
