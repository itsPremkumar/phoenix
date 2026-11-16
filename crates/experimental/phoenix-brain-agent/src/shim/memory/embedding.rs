use super::db::Store;
#[cfg(feature = "local-gguf")]
use super::local_engine::{DEFAULT_EMBED_MODEL_URI, EmbeddingEngine, pull_model};
use once_cell::sync::OnceCell;
use std::sync::Mutex;

#[cfg(feature = "local-gguf")]
static ENGINE: OnceCell<Mutex<EmbeddingEngine>> = OnceCell::new();

#[cfg(feature = "local-gguf")]
fn silence_llama_logs() {
    use llama_cpp_2::{LogOptions, send_logs_to_tracing};
    send_logs_to_tracing(LogOptions::default().with_logs_enabled(false));
}

#[cfg(feature = "local-gguf")]
pub fn get_engine() -> Result<&'static Mutex<EmbeddingEngine>, String> {
    if !super::vector_enabled() {
        return Err(
            "Vector embeddings disabled by config [memory].vector_enabled = false".to_string(),
        );
    }

    if super::embedding_api_configured() {
        return Err("Local engine not used: [memory.embedding] API configured".to_string());
    }

    ENGINE.get_or_try_init(|| {
        check_cpu_features()?;
        silence_llama_logs();

        let _fd_guard = crate::utils::fd_suppress::suppress_stdio();

        let pull = pull_model(DEFAULT_EMBED_MODEL_URI, false)
            .map_err(|e| format!("Failed to pull embedding model: {e}"))?;

        let engine = EmbeddingEngine::new(&pull.path)
            .map_err(|e| format!("Failed to init embedding engine: {e}"))?;

        tracing::info!(
            "Embedding engine ready: {} ({:.1} MB)",
            pull.model,
            pull.size_bytes as f64 / 1_048_576.0
        );
        Ok(Mutex::new(engine))
    })
}

#[cfg(feature = "local-gguf")]
fn check_cpu_features() -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    {
        if !std::arch::is_x86_feature_detected!("avx") {
            return Err(
                "CPU lacks AVX — llama.cpp GGUF inference requires AVX (Sandy Bridge 2011+). \
                 Memory search will use FTS-only."
                    .to_string(),
            );
        }
    }
    Ok(())
}

#[cfg(feature = "local-gguf")]
pub fn engine_if_ready() -> Option<&'static Mutex<EmbeddingEngine>> {
    ENGINE.get()
}

const MAX_EMBED_BYTES: usize = 32_000;

pub(crate) fn chunks_for(body: &str) -> Vec<super::chunker::Chunk> {
    super::chunker::chunk_document(body, CHUNK_SIZE_CHARS, CHUNK_OVERLAP_CHARS)
}

const CHUNK_SIZE_CHARS: usize = 3200;
const CHUNK_OVERLAP_CHARS: usize = 480;

#[cfg(feature = "local-gguf")]
pub fn embed_content(store: &Mutex<Store>, body: &str) -> Result<(), String> {
    if !super::vector_enabled() {
        return Ok(());
    }
    if body.is_empty() {
        return Ok(());
    }
    let engine_mutex = engine_if_ready().ok_or("Embedding engine not initialized")?;
    let title = Store::extract_title(body);
    let hash = Store::hash_content(body);
    let now = crate::utils::string::utc_timestamp();

    for (seq, chunk) in chunks_for(body).into_iter().enumerate() {
        if chunk.text.len() > MAX_EMBED_BYTES {
            tracing::warn!(
                "Chunk {seq} still exceeds {MAX_EMBED_BYTES} bytes after chunking; skipping it"
            );
            continue;
        }

        let chunk_hash = Store::hash_content(&chunk.text);

        let needs_embed = {
            let store_lock = store
                .lock()
                .map_err(|e| format!("Store lock poisoned: {e}"))?;
            store_lock.chunk_needs_embedding(&hash, seq, &chunk_hash)?
        };

        if !needs_embed {
            tracing::debug!("Chunk {seq} unchanged (hash match), skipping embedding (#1107)");
            continue;
        }

        let emb = {
            let mut engine = engine_mutex
                .lock()
                .map_err(|e| format!("Engine lock poisoned: {e}"))?;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                engine.embed_document(&chunk.text, Some(&title))
            }))
            .map_err(|_| "llama.cpp panicked during embedding".to_string())?
            .map_err(|e| format!("Embedding failed: {e}"))?
        };

        store
            .lock()
            .map_err(|e| format!("Store lock poisoned: {e}"))?
            .insert_embedding(
                &hash,
                seq,
                chunk.pos,
                &emb.embedding,
                &emb.model,
                &now,
                Some(&chunk_hash),
            )
            .map_err(|e| format!("Failed to store embedding: {e}"))?;
    }

    Ok(())
}

pub(super) async fn run_api_backfill(store: &'static Mutex<Store>) -> (usize, usize) {
    match super::store::clear_skipped_placeholders() {
        Ok(0) => {}
        Ok(n) => tracing::info!("API backfill: reopened {n} previously skipped documents"),
        Err(e) => tracing::warn!("API backfill: placeholder sweep failed, continuing: {e}"),
    }

    let needing = tokio::task::spawn_blocking(move || {
        store
            .lock()
            .ok()
            .and_then(|s| s.get_hashes_needing_embedding().ok())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();

    let count = needing.len();
    if count == 0 {
        return (0, 0);
    }

    let model_name = super::embedding_api_config()
        .and_then(|c| c.model)
        .unwrap_or_else(|| "api-embedding".to_string());

    tracing::info!("API backfill: embedding {count} documents");
    let mut stored = 0usize;
    let mut last_error: Option<String> = None;

    for (hash, path, body) in &needing {
        let mut chunks_stored = 0usize;
        for (seq, chunk) in chunks_for(body).into_iter().enumerate() {
            let chunk_hash = Store::hash_content(&chunk.text);

            let needs_embed = match store.lock() {
                Ok(s) => match s.chunk_needs_embedding(hash, seq, &chunk_hash) {
                    Ok(needs) => needs,
                    Err(e) => {
                        tracing::warn!(
                            "API backfill: chunk_needs_embedding failed for chunk {seq}: {e}"
                        );
                        true
                    }
                },
                Err(e) => {
                    tracing::warn!("API backfill: store lock poisoned: {e}");
                    true
                }
            };

            if !needs_embed {
                tracing::debug!("API backfill: chunk {seq} unchanged, skipping (#1107)");
                chunks_stored += 1;
                continue;
            }

            match embed_via_api(&chunk.text).await {
                Ok(embedding) => {
                    let now = crate::utils::string::utc_timestamp();
                    if let Ok(s) = store.lock()
                        && s.insert_embedding(
                            hash,
                            seq,
                            chunk.pos,
                            &embedding,
                            &model_name,
                            &now,
                            Some(&chunk_hash),
                        )
                        .is_ok()
                    {
                        chunks_stored += 1;
                    }
                }
                Err(e) => {
                    tracing::warn!("API embed failed for '{path}' chunk {seq}: {e}");
                    last_error = Some(e);
                }
            }
        }
        if chunks_stored > 0 {
            stored += 1;
        }
    }

    match (stored, last_error) {
        (0, Some(e)) => {
            crate::config::health::record_failure(super::health_report::EMBEDDING_HEALTH_KEY, &e)
        }
        (n, _) if n > 0 => {
            crate::config::health::record_success(super::health_report::EMBEDDING_HEALTH_KEY)
        }
        _ => {}
    }

    tracing::info!("API backfilled {stored}/{count} embeddings");
    (stored, count)
}

#[cfg(feature = "local-gguf")]
pub(super) fn backfill_embeddings(store: &Mutex<Store>) {
    if !super::vector_enabled() {
        tracing::info!("Vector embeddings disabled — skipping backfill");
        return;
    }

    let engine_mutex = match get_engine() {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("Embedding engine unavailable, skipping backfill: {e}");
            return;
        }
    };

    match super::store::clear_skipped_placeholders() {
        Ok(0) => {}
        Ok(n) => tracing::info!("Backfill: reopened {n} previously skipped documents"),
        Err(e) => tracing::warn!("Backfill: placeholder sweep failed, continuing: {e}"),
    }

    let needing = match store.lock() {
        Ok(s) => s.get_hashes_needing_embedding().unwrap_or_default(),
        Err(_) => return,
    };

    if needing.is_empty() {
        return;
    }

    let count = needing.len();
    tracing::info!("Backfilling embeddings for {count} documents");

    let now = crate::utils::string::utc_timestamp();
    let mut stored = 0usize;

    for (i, (hash, path, body)) in needing.iter().enumerate() {
        tracing::info!(
            "Embedding {}/{}: path={}, body_len={}, hash={}",
            i + 1,
            count,
            path,
            body.len(),
            hash
        );

        let title = Store::extract_title(body);
        let mut chunks_stored = 0usize;

        for (seq, chunk) in chunks_for(body).into_iter().enumerate() {
            if chunk.text.len() > MAX_EMBED_BYTES {
                tracing::warn!(
                    "Chunk {seq} of '{path}' exceeds {MAX_EMBED_BYTES} bytes after chunking; \
                     skipping that chunk"
                );
                continue;
            }

            let chunk_hash = Store::hash_content(&chunk.text);

            let needs_embed = match store.lock() {
                Ok(s) => match s.chunk_needs_embedding(hash, seq, &chunk_hash) {
                    Ok(needs) => needs,
                    Err(e) => {
                        tracing::warn!(
                            "Backfill: chunk_needs_embedding failed for chunk {seq}: {e}"
                        );
                        true
                    }
                },
                Err(e) => {
                    tracing::warn!("Backfill: store lock poisoned: {e}");
                    true
                }
            };

            if !needs_embed {
                tracing::debug!("Backfill: chunk {seq} unchanged, skipping (#1107)");
                chunks_stored += 1;
                continue;
            }

            let emb = {
                let mut engine = match engine_mutex.lock() {
                    Ok(e) => e,
                    Err(_) => return,
                };
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    engine.embed_document(&chunk.text, Some(&title))
                })) {
                    Ok(result) => result.ok(),
                    Err(_) => {
                        tracing::error!(
                            "llama.cpp panicked during backfill embed of '{path}' chunk {seq}"
                        );
                        continue;
                    }
                }
            };

            if let Some(emb) = emb
                && let Ok(s) = store.lock()
                && s.insert_embedding(
                    hash,
                    seq,
                    chunk.pos,
                    &emb.embedding,
                    &emb.model,
                    &now,
                    Some(&chunk_hash),
                )
                .is_ok()
            {
                chunks_stored += 1;
            }
        }

        if chunks_stored > 0 {
            stored += 1;
        }
    }

    tracing::info!("Backfilled {stored}/{count} embeddings");
}

#[derive(Debug, serde::Deserialize)]
struct EmbeddingApiResponse {
    data: Vec<EmbeddingData>,
}

#[derive(Debug, serde::Deserialize)]
struct EmbeddingData {
    embedding: Vec<f32>,
}

pub async fn embed_via_api(text: &str) -> Result<Vec<f32>, String> {
    let cfg = super::embedding_api_config().ok_or("No [memory.embedding] config")?;
    let url = cfg.url.as_ref().ok_or("embedding.url not set")?;
    let model = cfg.model.as_ref().ok_or("embedding.model not set")?;

    let endpoint = if url.ends_with("/embeddings") {
        url.clone()
    } else if url.ends_with('/') {
        format!("{}embeddings", url)
    } else {
        format!("{}/embeddings", url)
    };

    let mut body = serde_json::json!({
        "model": model,
        "input": text,
    });

    if let Some(dims) = cfg.dimensions {
        body["dimensions"] = serde_json::json!(dims);
    }

    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("Failed to build embedding client: {e}"))?;
    let mut request = client.post(&endpoint).json(&body);

    if let Some(ref key) = cfg.api_key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }

    let resp = request
        .send()
        .await
        .map_err(|e| format!("Embedding API request failed: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Embedding API error {status}: {body}"));
    }

    let api_resp: EmbeddingApiResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to decode embedding API response: {e}"))?;

    api_resp
        .data
        .into_iter()
        .next()
        .map(|d| d.embedding)
        .ok_or_else(|| "Embedding API returned no data".to_string())
}

pub async fn embed_content_api(store: &'static Mutex<Store>, body: &str) -> Result<(), String> {
    if !super::vector_enabled() {
        return Ok(());
    }
    if body.is_empty() {
        return Ok(());
    }
    let hash = Store::hash_content(body);
    let model_name = super::embedding_api_config()
        .and_then(|c| c.model)
        .unwrap_or_else(|| "api-embedding".to_string());
    let now = crate::utils::string::utc_timestamp();

    for (seq, chunk) in chunks_for(body).into_iter().enumerate() {
        let chunk_hash = Store::hash_content(&chunk.text);

        let needs_embed = {
            let store_lock = store
                .lock()
                .map_err(|e| format!("Store lock poisoned: {e}"))?;
            store_lock.chunk_needs_embedding(&hash, seq, &chunk_hash)?
        };

        if !needs_embed {
            tracing::debug!("Chunk {seq} unchanged (hash match), skipping API embedding (#1107)");
            continue;
        }

        let embedding = embed_via_api(&chunk.text).await?;
        store
            .lock()
            .map_err(|e| format!("Store lock poisoned: {e}"))?
            .insert_embedding(
                &hash,
                seq,
                chunk.pos,
                &embedding,
                &model_name,
                &now,
                Some(&chunk_hash),
            )
            .map_err(|e| format!("Failed to store API embedding: {e}"))?;
    }

    Ok(())
}

pub async fn embed_query_api(query: &str) -> Result<Vec<f32>, String> {
    embed_via_api(query).await
}

#[cfg(not(feature = "local-gguf"))]
pub fn get_engine() -> Result<&'static Mutex<EmbeddingEngine>, String> {
    Err("local GGUF embedding not compiled (feature `local-gguf`); \
         configure [memory.embedding] for the API path"
        .into())
}

#[cfg(not(feature = "local-gguf"))]
pub fn engine_if_ready() -> Option<&'static Mutex<EmbeddingEngine>> {
    None
}

#[cfg(not(feature = "local-gguf"))]
pub fn embed_content(_store: &Mutex<Store>, _body: &str) -> Result<(), String> {
    Err("local GGUF embedding not compiled (feature `local-gguf`); \
         configure [memory.embedding] for the API path"
        .into())
}

#[cfg(not(feature = "local-gguf"))]
pub(super) fn backfill_embeddings(_store: &Mutex<Store>) {
    tracing::info!("Local GGUF backfill not compiled; the API backfill covers embeddings");
}
