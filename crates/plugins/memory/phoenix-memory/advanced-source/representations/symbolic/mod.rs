//! Symbolic / structured representation (Tables, triples, SQL rows, typed JSON facts.).
mod encoder;
mod plugin;

pub use encoder::{ SymbolicEncoder, SymbolicEncoderTrait };
pub use plugin::SymbolicPlugin;
