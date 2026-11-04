//! Phoenix Self-Evolution Subsystem.

pub mod evaluator;
pub mod scaffold;
pub mod synthesizer;

pub use evaluator::{EvolutionEvaluator, FrictionPoint, FrictionSeverity};
pub use scaffold::PluginScaffolder;
pub use synthesizer::{SkillSynthesizer, SynthesizedSkill};
