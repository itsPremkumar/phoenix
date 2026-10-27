//! One module per memory kind. Each folder is a self-contained plugin that
//! registers its typed `Store` into the `PluginRegistry`.

pub mod affective;
pub mod belief;
pub mod conversational;
pub mod declarative;
pub mod episodic;
pub mod event;
pub mod experience;
pub mod goal;
pub mod knowledge;
pub mod long_term;
pub mod negative;
pub mod note;
pub mod parametric;
pub mod persona;
pub mod preference;
pub mod procedural;
pub mod project;
pub mod prospective;
pub mod reflective;
pub mod semantic;
pub mod short_term;
pub mod social;
pub mod spatial;
pub mod summary;
pub mod task_plan;
pub mod temporal;
pub mod confidence;
pub mod shared;
pub mod working;
