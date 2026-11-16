#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PluginIdentity {
    Remote { remote_plugin_id: String },
    Local { plugin_id: String },
}

impl PluginIdentity {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Remote { remote_plugin_id } => remote_plugin_id,
            Self::Local { plugin_id } => plugin_id,
        }
    }
}
