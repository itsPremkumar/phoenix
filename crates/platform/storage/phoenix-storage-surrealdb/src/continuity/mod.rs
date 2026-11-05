//! Phoenix Continuity Engine (`continuity.*`)
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Provides cross-platform identity mapping, canonical context graph,
//! multi-signal context assembly, DLP privacy policy guards, and session handoff.

pub mod assembler;
pub mod checkpoint_routes;
pub mod connectors;
pub mod context_graph;
pub mod handoff;
pub mod identity;
pub mod plugin;
pub mod policy;
pub mod router;

pub use assembler::{AssemblerConfig, ContextAssembler, ContextCitation, ContextPackage};
pub use connectors::{
    Connector, ConnectorCapabilities, FeishuConnector, GitHubConnector, IngestedItem,
    LocalFilesConnector,
};
pub use context_graph::{
    ContextCommitment, ContextDecision, ContextEntity, ContextEntityKind, ContextFact, ContextLink,
    ContextRelationKind, ContextSensitivity,
};
pub use handoff::{SessionHandoffManager, SessionSnapshot};
pub use identity::{CanonicalUser, ExternalIdentityMapping, IdentityResolver, PlatformKind};
pub use plugin::ContinuityPlugin;
pub use policy::{CrossPlatformPolicy, DestinationPrivacyLevel, PolicyVerdict};
