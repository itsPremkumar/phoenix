//! Universal Plugin Architecture subsystem.

pub mod catalog;
pub mod manifest;

pub use catalog::{CatalogueEntry, PluginFamily, UNIVERSAL_CATALOGUE};
pub use manifest::{
    CapabilityDeclaration, ChannelDeclaration, FilesystemPermissions, NetworkPermissions,
    PluginMetadata, PluginPermissions, PluginRuntimeType, PluginSpec, ResourceQuotas, RiskLevel,
    SourceDeclaration, UniversalPluginManifest,
};
