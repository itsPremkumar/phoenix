use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::Value;

use crate::{
    validate_manifest, PhoenixPlugin, PluginContext, PluginError, PluginFactory, PluginManifest,
};

pub struct FactoryPlugin {
    manifest: PluginManifest,
    factory: Arc<dyn PluginFactory>,
    instance: Mutex<Option<Arc<dyn PhoenixPlugin>>>,
}

impl std::fmt::Debug for FactoryPlugin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FactoryPlugin")
            .field("manifest", &self.manifest)
            .field("factory", &format_args!("dyn PluginFactory"))
            .field(
                "instance",
                &self.instance.try_lock().map(|slot| slot.is_some()),
            )
            .finish()
    }
}

impl FactoryPlugin {
    /// Build a plugin from `factory`'s preflight manifest.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the factory manifest is invalid.
    pub fn new(factory: Arc<dyn PluginFactory>) -> Result<Self, PluginError> {
        let manifest = factory.manifest();
        validate_manifest(&manifest)?;
        Ok(Self {
            manifest,
            factory,
            instance: Mutex::new(None),
        })
    }
}

#[async_trait]
impl PhoenixPlugin for FactoryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        self.factory.validate_settings(settings)
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let instance = self.factory.create(&context).await?;
        {
            let mut slot = self
                .instance
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if slot.is_some() {
                return Err("factory instance is already active".into());
            }
            *slot = Some(instance.clone());
        }
        if instance.manifest() != self.manifest {
            return Err("factory instance manifest differs from its preflight descriptor".into());
        }
        instance.validate_settings(context.settings())?;
        instance.activate(context).await
    }

    async fn health_check(&self) -> Result<(), String> {
        let instance = self
            .instance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match instance {
            Some(instance) => instance.health_check().await,
            None => Err("factory has no active instance".into()),
        }
    }

    async fn deactivate(&self) -> Result<(), String> {
        let instance = self
            .instance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        match instance {
            Some(instance) => instance.deactivate().await,
            None => Ok(()),
        }
    }
}
