//! The layer, exercised against a real datastore.
//!
//! These tests use the in-memory SurrealDB engine, so they run the real schema,
//! the real queries and the real constraints. A test that only checked the pure
//! functions would miss the half of the layer that talks to the database, and the
//! half that talks to the database is where the interesting failures are.

use phoenix_letta::store::LettaStore;
use phoenix_letta::{
    Actor, BlockStore, DreamTrigger, Layout, MemoryBlock, MemoryConstraints, MemoryFile,
    MessageEntry, MessageSearchStore, ProposalState, SearchMode, SearchQuery,
};

fn block(label: &str, description: &str, value: &str) -> MemoryBlock {
    MemoryBlock {
        label: label.into(),
        value: value.into(),
        description: description.into(),
        limit: Some(1_000),
        read_only: false,
        version: 1,
        owner_id: "owner".into(),
        scope: "workspace".into(),
        metadata: None,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

#[tokio::test]
async fn the_schema_is_applied_and_the_store_answers() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    store.health_check().await.expect("the store answers");
}

#[tokio::test]
async fn a_block_is_written_read_and_edited() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let blocks = BlockStore::new(store);

    let mut persona = block("persona", "Who I am.", "I am Phoenix.");
    persona.owner_id = "owner".into();
    blocks.put(&persona).await.expect("the block is written");

    let read = blocks
        .get("owner", "workspace", "persona")
        .await
        .expect("the block is read")
        .expect("the block is there");
    assert_eq!(read.value, "I am Phoenix.");
    assert_eq!(read.description, "Who I am.");

    let edit = blocks
        .edit(
            "owner",
            "workspace",
            "persona",
            "I am Phoenix, and I remember.",
            Actor::Agent,
            Some("learned something"),
            None,
        )
        .await
        .expect("the edit lands");
    assert!(edit.changed);
    assert_eq!(edit.block.version, 2);

    let revisions = blocks
        .revisions("owner", "workspace", "persona", 10)
        .await
        .expect("the history is read");
    assert_eq!(revisions.len(), 1);
    assert_eq!(revisions[0].author, "agent");
}

#[tokio::test]
async fn a_read_only_block_refuses_the_agent_and_accepts_the_operator() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let blocks = BlockStore::new(store);

    let mut persona = block("persona", "Who I am.", "I am Phoenix.");
    persona.read_only = true;
    blocks.put(&persona).await.expect("the block is written");

    let refused = blocks
        .edit(
            "owner",
            "workspace",
            "persona",
            "I am somebody else.",
            Actor::Agent,
            None,
            None,
        )
        .await
        .expect_err("the agent is refused");
    assert!(refused.to_string().contains("read-only"));

    let accepted = blocks
        .edit(
            "owner",
            "workspace",
            "persona",
            "I am the operator's agent.",
            Actor::Operator,
            None,
            None,
        )
        .await
        .expect("the operator is accepted");
    assert!(accepted.changed);
}

#[tokio::test]
async fn a_block_over_its_limit_is_refused() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let blocks = BlockStore::new(store);

    let mut persona = block("persona", "Who I am.", "I am Phoenix.");
    persona.limit = Some(10);
    blocks.put(&persona).await.expect("the block is written");

    let refused = blocks
        .edit(
            "owner",
            "workspace",
            "persona",
            &"x".repeat(11),
            Actor::Agent,
            None,
            None,
        )
        .await
        .expect_err("the write is refused");
    assert!(refused.to_string().contains("over its limit"));
}

#[tokio::test]
async fn a_stale_version_is_refused() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let blocks = BlockStore::new(store);
    blocks
        .put(&block("persona", "Who I am.", "I am Phoenix."))
        .await
        .expect("the block is written");

    let refused = blocks
        .edit(
            "owner",
            "workspace",
            "persona",
            "I am Phoenix.",
            Actor::Agent,
            None,
            Some(7),
        )
        .await
        .expect_err("the write is refused");
    assert!(refused.to_string().contains("version"));
}

#[tokio::test]
async fn the_memory_filesystem_is_projected_and_read_back() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let memfs = store.memfs();

    let blocks = vec![
        block("persona", "Who I am.", "I am Phoenix."),
        block("reference/notes", "Project notes.", "Some notes."),
    ];
    let files = memfs
        .sync(
            "owner",
            "workspace",
            &blocks,
            Layout::RootMarker,
            "abc123",
            "Initial memory",
            "agent",
        )
        .await
        .expect("the tree is written");

    assert!(files.iter().any(|file| file.path == "MEMORY.md"));
    assert!(files.iter().any(|file| file.path == "persona.md"));
    assert!(files.iter().any(|file| file.path == "reference/MEMORY.md"));

    let read = memfs
        .read_tree("owner", "workspace")
        .await
        .expect("the tree is read");
    assert_eq!(read.len(), files.len());

    let commits = memfs
        .commits("owner", "workspace", 10)
        .await
        .expect("the history is read");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].message, "Initial memory");
}

#[tokio::test]
async fn a_message_is_indexed_and_found() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let search = MessageSearchStore::new(store);

    search
        .index(&MessageEntry {
            message_id: "m1".into(),
            thread_id: "t1".into(),
            run_id: Some("r1".into()),
            agent_id: None,
            role: "user".into(),
            content: "the retry logic lives in the uploader".into(),
            owner_id: "owner".into(),
            scope: "workspace".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        })
        .await
        .expect("the message is indexed");

    let outcome = search
        .search(&SearchQuery {
            text: "retry".into(),
            owner_id: "owner".into(),
            scope: "workspace".into(),
            vector: None,
            limit: 10,
            candidate_pool: 64,
            mode: SearchMode::Lexical,
        })
        .await
        .expect("the search runs");
    assert_eq!(outcome.strategy, "lexical");
    assert_eq!(outcome.hits.len(), 1);
    assert_eq!(outcome.hits[0].message_id, "m1");
    assert!(outcome.hits[0].content.contains("uploader"));
}

#[tokio::test]
async fn a_message_of_another_owner_is_not_returned() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let search = MessageSearchStore::new(store);

    search
        .index(&MessageEntry {
            message_id: "m1".into(),
            thread_id: "t1".into(),
            run_id: None,
            agent_id: None,
            role: "user".into(),
            content: "a secret".into(),
            owner_id: "someone-else".into(),
            scope: "workspace".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        })
        .await
        .expect("the message is indexed");

    let outcome = search
        .search(&SearchQuery {
            text: "secret".into(),
            owner_id: "owner".into(),
            scope: "workspace".into(),
            vector: None,
            limit: 10,
            candidate_pool: 64,
            mode: SearchMode::Lexical,
        })
        .await
        .expect("the search runs");
    assert!(outcome.hits.is_empty());
}

#[tokio::test]
async fn a_dream_run_proposes_and_the_proposal_is_decided() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let dreaming = store.dreaming();

    let run = dreaming
        .start("owner", "workspace", DreamTrigger::Manual)
        .await
        .expect("the run starts");
    assert_eq!(run.state, "running");

    let proposal = dreaming
        .propose(
            "owner",
            "workspace",
            &run.run_id,
            "block",
            "human",
            "The operator prefers pnpm.",
            "The operator said so twice.",
        )
        .await
        .expect("the proposal is recorded");
    assert_eq!(proposal.state, "proposed");

    dreaming
        .decide(
            "owner",
            "workspace",
            &proposal.proposal_id,
            ProposalState::Applied,
        )
        .await
        .expect("the proposal is decided");

    let waiting = dreaming
        .proposals("owner", "workspace", Some(ProposalState::Proposed), 10)
        .await
        .expect("the proposals are read");
    assert!(waiting.is_empty());

    let applied = dreaming
        .proposals("owner", "workspace", Some(ProposalState::Applied), 10)
        .await
        .expect("the proposals are read");
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].label, "human");
}

#[tokio::test]
async fn a_mod_is_installed_and_toggled() {
    let store = LettaStore::open_in_memory().await.expect("the store opens");
    let mods = store.mods();

    let manifest = phoenix_letta::ModManifest {
        id: "statusline".into(),
        name: "Status line".into(),
        version: "1.0.0".into(),
        description: "Shows the branch.".into(),
        capabilities: vec![phoenix_letta::Capability::UiPanels],
        panels: vec![phoenix_letta::ModPanel {
            id: "primary".into(),
            order: 0,
            title: "branch".into(),
        }],
        commands: Vec::new(),
        tools: Vec::new(),
        events: Vec::new(),
    };
    let mut installed = phoenix_letta::mods::install(
        &manifest,
        phoenix_letta::ModSource::Project,
        ".phoenix/mods/statusline.json",
    );
    installed.owner_id = "owner".into();
    mods.put(&installed).await.expect("the mod is installed");

    let read = mods
        .get("owner", "statusline")
        .await
        .expect("the mod is read")
        .expect("the mod is there");
    assert!(read.enabled);

    mods.set_enabled("owner", "statusline", false)
        .await
        .expect("the mod is disabled");
    let read = mods
        .get("owner", "statusline")
        .await
        .expect("the mod is read")
        .expect("the mod is there");
    assert!(!read.enabled);
}

#[test]
fn the_constraints_reject_a_tree_that_is_too_deep() {
    let mut constraints = MemoryConstraints::default();
    constraints.max_depth = Some(1);
    let files = vec![
        MemoryFile::new("MEMORY.md", "# Memory\n"),
        MemoryFile::new("a/b/c.md", "---\nname: c\ndescription: d\n---\nbody"),
    ];
    let report = phoenix_letta::validate_tree(&files, &constraints, Layout::RootMarker, true, None);
    assert!(!report.is_ok());
    assert!(report.errors.iter().any(|error| error.contains("maxDepth")));
}
