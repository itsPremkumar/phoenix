use super::settings::read_memory_config;
use crate::shim::config::EmbeddingConfig;

pub(crate) fn embedding_api_configured() -> bool {
    let cfg = read_memory_config();
    cfg.vector_enabled
        && cfg
            .embedding
            .as_ref()
            .is_some_and(|e| e.url.is_some() && e.model.is_some())
}

pub(crate) fn embedding_api_config() -> Option<EmbeddingConfig> {
    read_memory_config().embedding
}

pub(crate) fn embedding_dimensions() -> usize {
    let cfg = read_memory_config();
    if let Some(ref emb) = cfg.embedding
        && let Some(dims) = emb.dimensions
    {
        return dims;
    }
    768
}
