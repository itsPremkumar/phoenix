macro_rules! expose_declarative_provider {
    ($module:ident, $definition:expr) => {
        pub mod $module {
            use anyhow::Result;

            use crate::providers::{
                api_client::TlsConfig,
                base::Provider,
                declarative::{from_json, KeyResolver},
            };

            // Legacy provider JSON deleted in Wave 3. Real definitions come
            // from config/providers.toml via the model-config service.
            #[allow(dead_code)]
            pub const LEGACY_DEFINITION: &str = $definition;
            pub const JSON: &str = "";

            pub fn create(
                tls_config: Option<TlsConfig>,
                key_resolver: impl KeyResolver,
            ) -> Result<Box<dyn Provider>> {
                from_json(JSON, tls_config, key_resolver)
            }
        }
    };
}

macro_rules! expose_declarative_providers {
    ($($module:ident),+ $(,)?) => {
        $(expose_declarative_provider!($module, stringify!($module));)+

        pub(crate) fn fixed_provider_configs() -> anyhow::Result<Vec<DeclarativeProviderConfig>> {
            fixed_provider_config_entries()
                .into_iter()
                .map(|(_, json)| deserialize_provider_config(json))
                .collect()
        }

        pub(crate) fn fixed_provider_config_entries() -> Vec<(&'static str, &'static str)> {
            vec![$((concat!(stringify!($module), ".json"), $module::JSON)),+]
        }
    };
}
