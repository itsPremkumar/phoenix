//! Store — the memory database, owned by the brain agent.
//!
//! This is the SurrealDB port of the upstream SQLite store: same public
//! surface, same semantics, one engine. The SQLite schema's three tables
//! map onto two denormalized ones (see `shim::db::schema`):
//!
//! | SQLite | SurrealDB |
//! |---|---|
//! | `content` + `documents` | `brain_document` (body inline — the old three-table join is one table) |
//! | `documents_fts` (FTS5) | the `brain_document_fts` BM25 index |
//! | `content_vectors` + `vectors_vec` | `brain_chunk_vector` (chunk metadata + embedding inline) |
//! | `symbols` / `call_edges` / `imports` | `brain_symbol` / `brain_call_edge` / `brain_import` (code-graph feature) |
//!
//! The store is SYNCHRONOUS by design: every method blocks on its own
//! embedded runtime, exactly as the SQLite calls blocked under the mutex.
//! Callers keep their `Mutex<Store>` patterns untouched; the blocking is
//! bounded datastore I/O, not a nested-runtime hazard, because the runtime
//! is owned by the store and never re-enters the caller's executor.

use std::path::{Path, PathBuf};

use surrealdb::types::SurrealValue;

use crate::shim::db::store::BrainStore;
use crate::shim::db::store::{optional, value};

/// One indexed document row plus its body when loaded.
#[derive(Debug, Clone)]
pub struct DocumentResult {
    pub collection_name: String,
    pub path: String,
    pub display_path: String,
    pub title: String,
    pub hash: String,
    pub modified_at: String,
    pub body: Option<String>,
}

/// A scored search hit.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub doc: DocumentResult,
    pub score: f64,
}

/// How much of the store is vectorised (#1067).
///
/// `documents_unembedded` and `last_embedded_at` are the two numbers that make
/// a stalled backfill visible: a store with 65 of 66 documents waiting and a
/// last-embedded date three months old is broken, and nothing said so before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VectorStats {
    /// Active documents in the index.
    pub documents_active: usize,
    /// Active documents with no vector row at all.
    pub documents_unembedded: usize,
    /// Rows in the chunk-vector table, one per embedded chunk.
    pub vector_rows: usize,
    /// UTC timestamp of the most recent embedding, if any.
    pub last_embedded_at: Option<String>,
}

/// The database store: one embedded SurrealDB datastore per database path,
/// owned by the caller behind a Mutex (see `super::store`).
#[derive(Debug)]
pub struct Store {
    pool: BrainStore,
    db_path: PathBuf,
}

impl Store {
    /// Open (or create) the store at `db_path` and initialize the schema.
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create store dir: {e}"))?;
        }
        // Owned current-thread runtime: the store blocks on its own engine,
        // so callers never need an async context to touch memory.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("Failed to build the memory store runtime: {e}"))?;
        let pool = runtime
            .block_on(BrainStore::open(db_path))
            .map_err(|e| format!("Failed to open {}: {e}", db_path.display()))?;
        Ok(Self {
            pool,
            db_path: db_path.to_path_buf(),
        })
    }

    /// Database file path — now the datastore directory.
    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Hash content using SHA256. Must stay byte-compatible with hashes
    /// already stored (they are the foreign keys into `content`).
    #[must_use]
    pub fn hash_content(content: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(content.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Extract title from markdown content (first `#` or `##` heading).
    #[must_use]
    pub fn extract_title(content: &str) -> String {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("# ") {
                return rest.trim().to_string();
            }
            if let Some(rest) = trimmed.strip_prefix("## ") {
                return rest.trim().to_string();
            }
        }
        String::new()
    }

    /// Insert content into content-addressable storage.
    pub fn insert_content(
        &self,
        hash: &str,
        content: &str,
        created_at: &str,
    ) -> Result<(), String> {
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "UPSERT type::record('brain_content', $hash) SET \
                     doc: $doc, created_at: $created_at;",
                )
                .bind(("hash", value(hash.to_string())))
                .bind(("doc", value(content.to_string())))
                .bind(("created_at", value(created_at.to_string())))
                .await
                .map_err(|e| format!("insert_content: {e}"))?
                .check()
                .map_err(|e| format!("insert_content: {e}"))?;
            Ok(())
        })
    }

    /// Insert (or reactivate/update) a document record. The body rides in
    /// from the content-addressable row the caller just wrote.
    pub fn insert_document(
        &self,
        collection: &str,
        path: &str,
        title: &str,
        hash: &str,
        created_at: &str,
        modified_at: &str,
    ) -> Result<(), String> {
        let key = format!("{collection}|{path}");
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "UPSERT type::record('brain_document', $key) SET \
                     collection: $collection, path: $path, title: $title, hash: $hash, \
                     body: (SELECT VALUE doc FROM brain_content WHERE record_id = $hash LIMIT 1), \
                     active: true, created_at: $created_at, updated_at: $modified_at;",
                )
                .bind(("key", value(key)))
                .bind(("collection", value(collection.to_string())))
                .bind(("path", value(path.to_string())))
                .bind(("title", value(title.to_string())))
                .bind(("hash", value(hash.to_string())))
                .bind(("created_at", value(created_at.to_string())))
                .bind(("modified_at", value(modified_at.to_string())))
                .await
                .map_err(|e| format!("insert_document: {e}"))?
                .check()
                .map_err(|e| format!("insert_document: {e}"))?;
            Ok(())
        })
    }

    /// Find an active document by collection and path. The first tuple slot
    /// is a compatibility placeholder for the old SQLite rowid, which no
    /// downstream code uses.
    pub fn find_active_document(
        &self,
        collection: &str,
        path: &str,
    ) -> Result<Option<(i64, String, String)>, String> {
        #[derive(SurrealValue)]
        struct Row {
            hash: String,
            title: String,
        }
        let key = format!("{collection}|{path}");
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT hash, title FROM brain_document \
                     WHERE record_id = $key AND active = true LIMIT 1;",
                )
                .bind(("key", value(key)))
                .await
                .map_err(|e| format!("find_active_document: {e}"))?
                .check()
                .map_err(|e| format!("find_active_document: {e}"))?;
            response
                .take(0)
                .map_err(|e| format!("find_active_document: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .next()
            .map(|row| (0, row.hash, row.title)))
    }

    /// Deactivate a document (soft delete).
    pub fn deactivate_document(&self, collection: &str, path: &str) -> Result<(), String> {
        let key = format!("{collection}|{path}");
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "UPDATE brain_document SET active = false, updated_at: $now \
                     WHERE record_id = $key;",
                )
                .bind(("key", value(key)))
                .bind(("now", value(now())))
                .await
                .map_err(|e| format!("deactivate_document: {e}"))?
                .check()
                .map_err(|e| format!("deactivate_document: {e}"))?;
            Ok(())
        })
    }

    /// All active document paths in a collection.
    pub fn get_active_document_paths(&self, collection: &str) -> Result<Vec<String>, String> {
        #[derive(SurrealValue)]
        struct Row {
            path: String,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT path FROM brain_document \
                     WHERE collection = $collection AND active = true;",
                )
                .bind(("collection", value(collection.to_string())))
                .await
                .map_err(|e| format!("get_active_document_paths: {e}"))?
                .check()
                .map_err(|e| format!("get_active_document_paths: {e}"))?;
            response.take(0).map_err(|e| format!("get_active_document_paths: {e}"))
        })?;
        Ok(rows.into_iter().map(|r| r.path).collect())
    }

    /// Load one active document with its full body.
    pub fn get_document(
        &self,
        collection: &str,
        path: &str,
    ) -> Result<Option<DocumentResult>, String> {
        #[derive(SurrealValue)]
        struct Row {
            title: String,
            hash: String,
            updated_at: String,
            body: Option<String>,
        }
        let key = format!("{collection}|{path}");
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT title, hash, updated_at, body FROM brain_document \
                     WHERE record_id = $key AND active = true LIMIT 1;",
                )
                .bind(("key", value(key)))
                .await
                .map_err(|e| format!("get_document: {e}"))?
                .check()
                .map_err(|e| format!("get_document: {e}"))?;
            response.take(0).map_err(|e| format!("get_document: {e}"))
        })?;
        Ok(rows.into_iter().next().map(|row| DocumentResult {
            collection_name: collection.to_string(),
            path: path.to_string(),
            display_path: format!("{collection}/{path}"),
            title: row.title,
            hash: row.hash,
            modified_at: row.updated_at,
            body: row.body,
        }))
    }

    /// Full-text search (BM25) over active documents, optionally restricted
    /// to one collection. The engine's BM25 scores are already
    /// higher-is-better, so no negation is needed.
    pub fn search_fts(
        &self,
        query: &str,
        limit: usize,
        collection: Option<&str>,
    ) -> Result<Vec<SearchResult>, String> {
        #[derive(SurrealValue)]
        struct Row {
            collection: String,
            path: String,
            title: String,
            hash: String,
            updated_at: String,
            score: f64,
        }
        let sql = if collection.is_some() {
            "SELECT collection, path, title, hash, updated_at, search::score(1) AS score \
             FROM brain_document WHERE body @1@ $query AND collection = $collection \
             AND active = true ORDER BY score DESC LIMIT $limit;"
        } else {
            "SELECT collection, path, title, hash, updated_at, search::score(1) AS score \
             FROM brain_document WHERE body @1@ $query AND active = true \
             ORDER BY score DESC LIMIT $limit;"
        };
        let mut builder = self
            .pool
            .db()
            .query(sql)
            .bind(("query", value(query.to_string())))
            .bind(("limit", value(limit as u32)));
        if let Some(collection) = collection {
            builder = builder.bind(("collection", value(collection.to_string())));
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = builder
                .await
                .map_err(|e| format!("search_fts: {e}"))?
                .check()
                .map_err(|e| format!("search_fts: {e}"))?;
            response.take(0).map_err(|e| format!("search_fts: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .map(|row| SearchResult {
                score: row.score,
                doc: DocumentResult {
                    collection_name: row.collection.clone(),
                    display_path: format!("{}/{path}", row.collection),
                    path: row.path,
                    title: row.title,
                    hash: row.hash,
                    modified_at: row.updated_at,
                    body: None,
                },
            })
            .collect())
    }

    /// No-op: the chunk-vector table exists in the schema from the first
    /// open. Dimensions are not enforced; rows carry whatever the
    /// configured backend produced.
    pub fn ensure_vector_table(&self, _dimensions: usize) -> Result<(), String> {
        Ok(())
    }

    /// Create symbol graph tables for the code-graph feature. The tables
    /// exist in the schema from the first open; this stays for surface
    /// compatibility.
    #[cfg(feature = "code-graph")]
    pub fn ensure_symbol_tables(&self) -> Result<(), String> {
        Ok(())
    }

    /// Row counts for the symbol graph tables: (symbols, call_edges, imports).
    #[cfg(feature = "code-graph")]
    pub fn symbol_graph_counts(&self) -> Result<(i64, i64, i64), String> {
        let symbols = self.scalar("SELECT count() AS total FROM brain_symbol GROUP ALL;")?;
        let edges = self.scalar("SELECT count() AS total FROM brain_call_edge GROUP ALL;")?;
        let imports = self.scalar("SELECT count() AS total FROM brain_import GROUP ALL;")?;
        Ok((symbols, edges, imports))
    }

    /// Insert a symbol into the symbol graph.
    #[cfg(feature = "code-graph")]
    pub fn insert_symbol(
        &self,
        symbol_name: &str,
        kind: &str,
        file_path: &str,
        start_line: usize,
        end_line: usize,
    ) -> Result<(), String> {
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "CREATE brain_symbol CONTENT \
                     { symbol_name: $name, kind: $kind, file_path: $file, \
                     start_line: $start, end_line: $end, indexed_at: $now };",
                )
                .bind(("name", value(symbol_name.to_string())))
                .bind(("kind", value(kind.to_string())))
                .bind(("file", value(file_path.to_string())))
                .bind(("start", value(start_line as i64)))
                .bind(("end", value(end_line as i64)))
                .bind(("now", value(now())))
                .await
                .map_err(|e| format!("insert_symbol: {e}"))?
                .check()
                .map_err(|e| format!("insert_symbol: {e}"))?;
            Ok(())
        })
    }

    /// Insert a call edge (caller → callee).
    #[cfg(feature = "code-graph")]
    pub fn insert_call_edge(
        &self,
        caller_symbol: &str,
        callee_symbol: &str,
        file_path: &str,
        call_line: usize,
    ) -> Result<(), String> {
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "CREATE brain_call_edge CONTENT \
                     { caller_symbol: $caller, callee_symbol: $callee, \
                     file_path: $file, call_line: $line, indexed_at: $now };",
                )
                .bind(("caller", value(caller_symbol.to_string())))
                .bind(("callee", value(callee_symbol.to_string())))
                .bind(("file", value(file_path.to_string())))
                .bind(("line", value(call_line as i64)))
                .bind(("now", value(now())))
                .await
                .map_err(|e| format!("insert_call_edge: {e}"))?
                .check()
                .map_err(|e| format!("insert_call_edge: {e}"))?;
            Ok(())
        })
    }

    /// Insert an import.
    #[cfg(feature = "code-graph")]
    pub fn insert_import(
        &self,
        module_path: &str,
        file_path: &str,
        import_line: usize,
    ) -> Result<(), String> {
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "CREATE brain_import CONTENT \
                     { module_path: $module, file_path: $file, \
                     import_line: $line, indexed_at: $now };",
                )
                .bind(("module", value(module_path.to_string())))
                .bind(("file", value(file_path.to_string())))
                .bind(("line", value(import_line as i64)))
                .bind(("now", value(now())))
                .await
                .map_err(|e| format!("insert_import: {e}"))?
                .check()
                .map_err(|e| format!("insert_import: {e}"))?;
            Ok(())
        })
    }

    /// Query symbols by name (exact match): (kind, file, start, end).
    #[cfg(feature = "code-graph")]
    pub fn query_symbols_by_name(
        &self,
        name: &str,
    ) -> Result<Vec<(String, String, usize, usize)>, String> {
        #[derive(SurrealValue)]
        struct Row {
            kind: String,
            file_path: String,
            start_line: i64,
            end_line: i64,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT kind, file_path, start_line, end_line FROM brain_symbol \
                     WHERE symbol_name = $name;",
                )
                .bind(("name", value(name.to_string())))
                .await
                .map_err(|e| format!("query_symbols_by_name: {e}"))?
                .check()
                .map_err(|e| format!("query_symbols_by_name: {e}"))?;
            response.take(0).map_err(|e| format!("query_symbols_by_name: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .map(|r| (r.kind, r.file_path, r.start_line as usize, r.end_line as usize))
            .collect())
    }

    /// Callers of a symbol: (caller, file, call_line).
    #[cfg(feature = "code-graph")]
    pub fn query_callers_of(&self, callee: &str) -> Result<Vec<(String, String, usize)>, String> {
        #[derive(SurrealValue)]
        struct Row {
            caller_symbol: String,
            file_path: String,
            call_line: i64,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT caller_symbol, file_path, call_line FROM brain_call_edge \
                     WHERE callee_symbol = $callee;",
                )
                .bind(("callee", value(callee.to_string())))
                .await
                .map_err(|e| format!("query_callers_of: {e}"))?
                .check()
                .map_err(|e| format!("query_callers_of: {e}"))?;
            response.take(0).map_err(|e| format!("query_callers_of: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .map(|r| (r.caller_symbol, r.file_path, r.call_line as usize))
            .collect())
    }

    /// Callees of a symbol: (callee, file, call_line).
    #[cfg(feature = "code-graph")]
    pub fn query_callees_of(&self, caller: &str) -> Result<Vec<(String, String, usize)>, String> {
        #[derive(SurrealValue)]
        struct Row {
            callee_symbol: String,
            file_path: String,
            call_line: i64,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT callee_symbol, file_path, call_line FROM brain_call_edge \
                     WHERE caller_symbol = $caller;",
                )
                .bind(("caller", value(caller.to_string())))
                .await
                .map_err(|e| format!("query_callees_of: {e}"))?
                .check()
                .map_err(|e| format!("query_callees_of: {e}"))?;
            response.take(0).map_err(|e| format!("query_callees_of: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .map(|r| (r.callee_symbol, r.file_path, r.call_line as usize))
            .collect())
    }

    /// Transitive callers up to `max_depth` hops, computed in Rust (the
    /// graph is small; the recursive SQL the SQLite version used maps to a
    /// BFS over the edge rows). Returns (caller, file, line, depth) with
    /// each caller at its SHALLOWEST depth.
    #[cfg(feature = "code-graph")]
    pub fn query_transitive_callers(
        &self,
        callee: &str,
        max_depth: usize,
    ) -> Result<Vec<(String, String, usize, usize)>, String> {
        use std::collections::{HashMap, HashSet, VecDeque};
        let direct = self.query_callers_of(callee)?;
        let mut seen: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<(String, usize)> = VecDeque::new();
        let mut files: HashMap<String, (String, usize)> = HashMap::new();
        let mut out: Vec<(String, String, usize, usize)> = Vec::new();
        for (caller, file, line) in direct {
            seen.insert(caller.clone());
            files.insert(caller.clone(), (file, line));
            queue.push_back((caller, 1));
        }
        while let Some((symbol, depth)) = queue.pop_front() {
            let (file, line) = files.get(&symbol).cloned().unwrap_or_default();
            out.push((symbol.clone(), file, line, depth));
            if depth >= max_depth {
                continue;
            }
            for (next, file, line) in self.query_callers_of(&symbol)? {
                if seen.insert(next.clone()) {
                    files.entry(next.clone()).or_insert((file, line));
                    queue.push_back((next, depth + 1));
                }
            }
        }
        out.sort_by(|a, b| a.3.cmp(&b.3).then_with(|| a.0.cmp(&b.0)));
        Ok(out)
    }

    /// Insert (or replace) an embedding for one chunk of a content hash.
    ///
    /// Writes the denormalized `brain_chunk_vector` row; the document's
    /// collection/path/title ride in from the `brain_document` row the
    /// hash belongs to, so the vector search table stays self-contained.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_embedding(
        &self,
        hash: &str,
        seq: usize,
        pos: usize,
        embedding: &[f32],
        model: &str,
        _embedded_at: &str,
        chunk_hash: Option<&str>,
    ) -> Result<(), String> {
        let hash_seq = format!("{hash}_{seq}");
        let embedding_json = serde_json::to_string(embedding)
            .map_err(|e| format!("insert_embedding encode: {e}"))?;
        self.runtime.block_on(async {
            self.pool
                .db()
                .query(
                    "UPSERT type::record('brain_chunk_vector', $hash_seq) SET \
                     collection: (SELECT VALUE collection FROM brain_document WHERE hash = $hash LIMIT 1) ?? 'memory', \
                     path: (SELECT VALUE path FROM brain_document WHERE hash = $hash LIMIT 1) ?? '', \
                     title: (SELECT VALUE title FROM brain_document WHERE hash = $hash LIMIT 1) ?? '', \
                     hash: $hash, seq: $seq, pos: $pos, model: $model, \
                     embedding: $embedding, \
                     active: (SELECT VALUE active FROM brain_document WHERE hash = $hash LIMIT 1) ?? true, \
                     chunk_hash: $chunk_hash, updated_at: $now;",
                )
                .bind(("hash_seq", value(hash_seq)))
                .bind(("hash", value(hash.to_string())))
                .bind(("seq", value(seq as i64)))
                .bind(("pos", value(pos as i64)))
                .bind(("model", value(model.to_string())))
                .bind(("embedding", value(embedding_json)))
                .bind(("chunk_hash", optional(chunk_hash.map(str::to_string))))
                .bind(("now", value(now())))
                .await
                .map_err(|e| format!("insert_embedding: {e}"))?
                .check()
                .map_err(|e| format!("insert_embedding: {e}"))?;
            Ok(())
        })
    }

    /// Check if a chunk needs re-embedding based on its content hash (#1107).
    pub fn chunk_needs_embedding(
        &self,
        hash: &str,
        seq: usize,
        chunk_hash: &str,
    ) -> Result<bool, String> {
        #[derive(SurrealValue)]
        struct Row {
            chunk_hash: Option<String>,
        }
        let hash_seq = format!("{hash}_{seq}");
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT chunk_hash FROM brain_chunk_vector WHERE record_id = $key LIMIT 1;",
                )
                .bind(("key", value(hash_seq)))
                .await
                .map_err(|e| format!("chunk_needs_embedding: {e}"))?
                .check()
                .map_err(|e| format!("chunk_needs_embedding: {e}"))?;
            response.take(0).map_err(|e| format!("chunk_needs_embedding: {e}"))
        })?;
        Ok(match rows.into_iter().next().and_then(|r| r.chunk_hash) {
            None => true,
            Some(stored) => stored != chunk_hash,
        })
    }

    /// Counts describing how much of the store is actually vectorised (#1067).
    pub fn vector_stats(&self) -> Result<VectorStats, String> {
        let documents_active = self.scalar(
            "SELECT count() AS total FROM brain_document WHERE active = true GROUP ALL;",
        )?;
        let documents_unembedded = self.scalar(
            "SELECT count() AS total FROM brain_document WHERE active = true \
             AND hash NOT IN (SELECT VALUE hash FROM brain_chunk_vector WHERE seq = 0) \
             GROUP ALL;",
        )?;
        let vector_rows =
            self.scalar("SELECT count() AS total FROM brain_chunk_vector GROUP ALL;")?;
        #[derive(SurrealValue)]
        struct Last {
            updated_at: Option<String>,
        }
        let rows: Vec<Last> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT updated_at FROM brain_chunk_vector \
                     ORDER BY updated_at DESC LIMIT 1;",
                )
                .await
                .map_err(|e| format!("vector_stats: {e}"))?
                .check()
                .map_err(|e| format!("vector_stats: {e}"))?;
            response.take(0).map_err(|e| format!("vector_stats: {e}"))
        })?;
        Ok(VectorStats {
            documents_active: documents_active as usize,
            documents_unembedded: documents_unembedded as usize,
            vector_rows: vector_rows as usize,
            last_embedded_at: rows.into_iter().next().and_then(|r| r.updated_at),
        })
    }

    /// Active documents with no `seq = 0` vector row yet: (hash, path, body).
    pub fn get_hashes_needing_embedding(
        &self,
    ) -> Result<Vec<(String, String, String)>, String> {
        #[derive(SurrealValue)]
        struct Row {
            hash: String,
            path: String,
            body: String,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "SELECT hash, path, body FROM brain_document \
                     WHERE active = true AND hash NOT IN \
                     (SELECT VALUE hash FROM brain_chunk_vector WHERE seq = 0);",
                )
                .await
                .map_err(|e| format!("get_hashes_needing_embedding: {e}"))?
                .check()
                .map_err(|e| format!("get_hashes_needing_embedding: {e}"))?;
            response.take(0).map_err(|e| format!("get_hashes_needing_embedding: {e}"))
        })?;
        Ok(rows
            .into_iter()
            .map(|r| (r.hash, r.path, r.body))
            .collect())
    }

    /// A single `count()` scalar, 0 when the table is empty.
    fn scalar(&self, sql: &str) -> Result<i64, String> {
        #[derive(SurrealValue)]
        struct Count {
            total: i64,
        }
        let rows: Vec<Count> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(sql)
                .await
                .map_err(|e| format!("scalar query failed: {e}"))?
                .check()
                .map_err(|e| format!("scalar query failed: {e}"))?;
            response.take(0).map_err(|e| format!("scalar decode failed: {e}"))
        })?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }

    /// Delete the `skipped-too-large` placeholder chunks (#998): the
    /// pre-chunking embedder wrote zero-length vectors so oversized content
    /// stopped retrying; with chunking those documents can now be embedded,
    /// and the placeholders are the only thing preventing it. Idempotent.
    pub fn clear_skipped_placeholders(&self) -> Result<usize, String> {
        #[derive(SurrealValue)]
        struct Row {
            record_id: String,
        }
        let rows: Vec<Row> = self.runtime.block_on(async {
            let mut response = self
                .pool
                .db()
                .query(
                    "DELETE FROM brain_chunk_vector WHERE model = 'skipped-too-large' \
                     RETURN BEFORE;",
                )
                .await
                .map_err(|e| format!("placeholder sweep failed: {e}"))?
                .check()
                .map_err(|e| format!("placeholder sweep failed: {e}"))?;
            response.take(0).map_err(|e| format!("placeholder sweep failed: {e}"))
        })?;
        let removed = rows.len();
        if removed > 0 {
            tracing::info!(
                "Cleared {removed} skipped-too-large embedding placeholders; \
                 those documents will be chunked and embedded on the next backfill"
            );
        }
        Ok(removed)
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
