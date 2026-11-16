use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use phoenix_agent_types::daemon::DaemonCommand;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::agents_view_forest::{
    ancestor_session_ids, build_rows, compute_rollups, has_session_children, resolve_selection,
    scope_ancestors, scope_root, scope_to_subtree, subtree_contains, AgentsViewRow, RowKind,
    ScopeRoot, SelectionKey, SessionActivity,
};
use crate::agents_view_state::truncate_text;
use crate::agents_view_state::{
    build_layout, filter_empty_sessions, filter_unified_sessions, parse_search_query,
    reconcile_unified_sessions, section_title, RowLayout, Section,
};

pub use crate::agents_view_forest::AgentsViewScope;
pub use crate::agents_view_forest::SelectionKey as AgentsViewSelectionKey;
use crate::daemon_client::{DaemonClient, DaemonClientEvent};
use crate::interactive::{SessionPanel, SessionSelection};
use crate::theme::{Theme, ThemeColor};
use crate::width::{pad_line, str_width};
use crate::Line;
mod data_input;

mod open_incident;

mod render;
#[cfg(test)]
use render::cell;
use render::Renderer;

mod delete;
mod heartbeats;
mod persistent_shells;
mod session_activity;

#[cfg(test)]
use delete::no_effect_summary;
use delete::{spawn_delete_dispatch, DeleteAction, PendingDelete};

mod rename;
use rename::{spawn_rename_dispatch, Rename};

mod reply;
use reply::{
    spawn_headline_fetch, spawn_kill_dispatch, spawn_reply_dispatch, KillRequest, ReplyRequest,
};

mod status;
use status::{Status, StatusTone};

#[derive(Debug, Clone)]
pub struct AgentsViewOptions {
    pub socket_path: PathBuf,
    pub cwd: PathBuf,
    pub session_dir: Option<PathBuf>,
    pub theme: String,
    pub version: String,
    pub anchor_session_id: Option<String>,
    pub scope: Option<AgentsViewScope>,
    pub query: Option<String>,
    pub expanded_ancestors: Vec<String>,
    pub selected_row_identity: Option<String>,
    pub selected_key: Option<SelectionKey>,
    pub status_message: Option<String>,
    pub keybindings: crate::keybindings::KeybindingsManager,
    pub show_hardware_cursor: bool,
    pub incident_notice_state: Option<crate::incident_notices::IncidentNoticeState>,
    pub create_config: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenedRow {
    pub selection: SessionSelection,
    pub expanded_ancestors: Vec<String>,
    pub selected_row_identity: String,
    pub selected_key: SelectionKey,
    pub rlm_depth: Option<u32>,
    pub has_children: bool,
    pub status_message: Option<String>,
    pub cwd: Option<String>,
    pub panel: Option<SessionPanel>,
}

pub enum AgentsViewUiMode {
    Terminal,
    Headless(AgentsHeadlessPlan),
}

#[derive(Debug, Clone)]
pub struct AgentsHeadlessPlan {
    pub steps: Vec<AgentsStep>,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone)]
pub enum AgentsStep {
    Type(String),
    Key(String),
    WaitSettle { timeout_ms: u64 },
    WaitRender { needle: String, timeout_ms: u64 },
    Click { row: usize, col: usize },
    Mouse(String),
    Notify(std::sync::Arc<tokio::sync::Notify>),
}

#[derive(Debug, Default)]
pub struct AgentsViewOutcome {
    pub selection: Option<SessionSelection>,
    pub frames: Vec<String>,
    pub query: Option<String>,
    pub scope_popped: bool,
    pub scope_dropped: bool,
    pub scope_back: bool,
    pub expanded_ancestors: Vec<String>,
    pub selected_row_identity: Option<String>,
    pub selected_key: Option<SelectionKey>,
    pub opened_rlm_depth: Option<u32>,
    pub opened_has_children: bool,
    pub opened_cwd: Option<std::path::PathBuf>,
    pub status_message: Option<String>,
    pub panel: Option<SessionPanel>,
    pub actions: Vec<&'static str>,
    pub incident_notice_state: crate::incident_notices::IncidentNoticeState,
}

const PULSE_INTERVAL_MS: u64 = 250;

const SAVED_CATALOG_RECONCILE_INTERVAL_MS: u64 = 75;

const SAVED_CATALOG_PAGE_FILES: u64 = 200;

#[derive(Clone)]
struct SavedMore {
    remaining: u64,
    cursor: String,
}

#[derive(Default)]
struct SavedCatalog {
    sessions: Vec<Value>,
    loaded: bool,
    more: Option<SavedMore>,
}

const ANCHOR_LOADING_HINT: &str = "Still loading sessions — press ↓ or ↑ to pick a session now.";

fn saved_catalog_timeout_ms() -> u64 {
    crate::daemon_client::LONG_RUNNING_REQUEST_TIMEOUT_MS
}

enum UiInput {
    Key(String),
    Paste(String),
    WaitRender {
        needle: String,
        timeout_ms: u64,
    },
    Mouse(crate::mouse::MouseEvent),
    Notify(std::sync::Arc<tokio::sync::Notify>),
    Resize,
    Settled,
    Done,
    SavedLoaded {
        sessions: Vec<Value>,
        more: Option<SavedMore>,
        continued: bool,
    },
    SavedFailed {
        error: String,
    },
    DeleteResult {
        message: String,
        tone: StatusTone,
        deleted_saved_path: Option<String>,
    },
    RenameResult {
        rename: Rename,
        outcome: Result<(), String>,
    },
    HeadlineResult {
        key: String,
        result: Result<Option<String>, String>,
    },
    ReplyProgress(String),
    ReplyResult {
        key: String,
        outcome: Result<reply::ReplySent, String>,
    },
    KillResult {
        key: String,
        outcome: Result<(), String>,
    },
    HeartbeatsLoaded {
        generation: u64,
        heartbeats: Vec<crate::heartbeats_picker::HeartbeatEntry>,
    },
    PersistentShellsLoaded(Option<Value>),
    PersistentShellTail {
        id: String,
        generation: u64,
        outcome: Result<String, String>,
    },
    PersistentShellKilled {
        id: String,
        outcome: Result<(), String>,
    },
    SessionActivityLoaded(Vec<session_activity::ActivityRead>),
}

pub struct AgentsViewLink {
    client: DaemonClient,
    events: mpsc::UnboundedReceiver<DaemonClientEvent>,
    saved: SavedCatalog,
    session_activity: std::collections::HashMap<String, SessionActivity>,
    persistent_shells: Value,
    activity_fetch: Option<tokio::sync::oneshot::Receiver<Vec<session_activity::ActivityRead>>>,
}

impl AgentsViewLink {
    async fn connect(socket_path: &std::path::Path) -> Result<Self> {
        let (client, events) = DaemonClient::connect_with_retry(socket_path).await?;
        Ok(Self {
            client,
            events,
            saved: SavedCatalog::default(),
            session_activity: std::collections::HashMap::new(),
            persistent_shells: Value::Null,
            activity_fetch: None,
        })
    }

    pub fn close(&self) {
        self.client.close();
    }
}

pub struct AgentsViewRun {
    pub outcome: AgentsViewOutcome,
    pub link: Option<AgentsViewLink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionEdge {
    First,
    Last,
}

struct AgentsViewMode {
    options: AgentsViewOptions,
    theme: Theme,
    roster: Vec<Value>,
    saved: Vec<Value>,
    rows: Vec<AgentsViewRow>,
    selected: usize,
    query: String,
    status: Option<Status>,
    notice: Option<String>,
    pending_delete: Option<PendingDelete>,
    composer: Composer,
    pending_rename: Option<Rename>,
    pending_reply: Option<ReplyRequest>,
    pending_kill: Option<KillRequest>,
    pending_headline: Option<(String, String)>,
    pending_delete_action: Option<DeleteAction>,
    deleted_saved_paths: std::collections::HashSet<String>,
    scope_root: Option<ScopeRoot>,
    scope_active: bool,
    scope_dropped: bool,
    expanded_parents: std::collections::HashSet<String>,
    program_shown_parents: std::collections::HashSet<String>,
    pending_ancestors: Option<Vec<String>>,
    selected_identity: Option<String>,
    selected_key: Option<SelectionKey>,
    anchor_selection_pending: bool,
    search_return: Option<(String, SelectionKey)>,
    exit_armed: bool,
    exit_guard: crate::exit_guard::ExitGuard,
    pulse: usize,
    running: bool,
    scope_popped: bool,
    scope_back: bool,
    opened: Option<OpenedRow>,
    keybindings: crate::keybindings::KeybindingsManager,
    last_height: usize,
    saved_fetch_failed: bool,
    incident_notice_state: crate::incident_notices::IncidentNoticeState,
    saved_query_rearm: bool,
    saved_stream: Vec<Value>,
    saved_catalog_loaded: bool,
    saved_more: Option<SavedMore>,
    saved_page_requested: bool,
    click_rows: Vec<(usize, usize)>,
    hover_row: Option<usize>,
    pressed_click: Option<PressedMouseClick>,
    actions: Vec<&'static str>,
    heartbeats: Vec<crate::heartbeats_picker::HeartbeatEntry>,
    persistent_shells: Value,
    shell_view: Option<crate::bash_view::BashView>,
    pending_shell_action: Option<crate::bash_view::BashViewAction>,
    pending_shell_open: Option<String>,
    session_activity: std::collections::HashMap<String, SessionActivity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PressedMouseClick {
    row: usize,
    dragged: bool,
}

enum Composer {
    Search,
    Rename(Box<rename::RenameComposer>),
    Reply(Box<reply::ReplyComposer>),
}

impl AgentsViewMode {
    fn new(mut options: AgentsViewOptions) -> Self {
        let theme = crate::app::load_theme(&options.theme);
        let query = options.query.clone().unwrap_or_default();
        let (status, notice) = match options.status_message.clone() {
            Some(message) if message.contains('\n') => (None, Some(message)),
            status => (status.as_deref().map(Status::transient), None),
        };
        let pending_ancestors =
            (!options.expanded_ancestors.is_empty()).then(|| options.expanded_ancestors.clone());
        let selected_identity = options.selected_row_identity.clone();
        let selected_key = options.selected_key.clone();
        let keybindings = options.keybindings.clone();
        let scope_root = options
            .scope
            .as_ref()
            .and_then(|scope| scope.session_id.as_deref());
        let anchor_selection_pending = options
            .anchor_session_id
            .as_deref()
            .is_some_and(|anchor| !anchor.is_empty() && Some(anchor) != scope_root);
        let incident_notice_state = options.incident_notice_state.take().unwrap_or_default();
        AgentsViewMode {
            options,
            theme,
            keybindings,
            last_height: 0,
            roster: Vec::new(),
            saved: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            query,
            status,
            notice,
            pending_delete: None,
            composer: Composer::Search,
            pending_rename: None,
            pending_reply: None,
            pending_kill: None,
            pending_headline: None,
            pending_delete_action: None,
            deleted_saved_paths: std::collections::HashSet::default(),
            scope_root: None,
            scope_active: false,
            scope_dropped: false,
            expanded_parents: std::collections::HashSet::default(),
            program_shown_parents: std::collections::HashSet::default(),
            pending_ancestors,
            selected_identity,
            selected_key,
            anchor_selection_pending,
            search_return: None,
            exit_armed: false,
            exit_guard: crate::exit_guard::ExitGuard::new(),
            pulse: 0,
            running: true,
            scope_popped: false,
            scope_back: false,
            opened: None,
            saved_fetch_failed: false,
            saved_query_rearm: false,
            saved_stream: Vec::new(),
            saved_catalog_loaded: false,
            saved_more: None,
            saved_page_requested: false,
            incident_notice_state,
            click_rows: Vec::new(),
            hover_row: None,
            pressed_click: None,
            actions: Vec::new(),
            heartbeats: Vec::new(),
            persistent_shells: Value::Null,
            shell_view: None,
            pending_shell_action: None,
            pending_shell_open: None,
            session_activity: std::collections::HashMap::new(),
        }
    }
}

async fn open_roster_link(
    options: &AgentsViewOptions,
    link: Option<AgentsViewLink>,
) -> Result<(
    DaemonClient,
    mpsc::UnboundedReceiver<DaemonClientEvent>,
    Vec<Value>,
    SavedCatalog,
)> {
    let AgentsViewLink {
        mut client,
        mut events,
        saved,
        ..
    } = match link {
        Some(link) => link,
        None => AgentsViewLink::connect(&options.socket_path)
            .await
            .with_context(|| "the agents view could not attach to the daemon")?,
    };
    let roster_subscribe = || DaemonCommand::RosterSubscribe {
        id: None,
        rest: serde_json::Map::default(),
    };
    let mut snapshot = client.request(roster_subscribe()).await;
    if snapshot.is_err() {
        client.close();
        let link = AgentsViewLink::connect(&options.socket_path)
            .await
            .with_context(|| "the agents view could not attach to the daemon")?;
        client = link.client;
        events = link.events;
        snapshot = client.request(roster_subscribe()).await;
    }
    let snapshot = snapshot?;
    if !snapshot.success {
        client.close();
        anyhow::bail!(
            "roster_subscribe failed: {}",
            snapshot.error.unwrap_or_default()
        );
    }
    let roster = snapshot
        .data
        .as_ref()
        .and_then(|data| data.get("roster"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok((client, events, roster, saved))
}

fn spawn_saved_catalog_fetch(
    client: &DaemonClient,
    ui_tx: mpsc::UnboundedSender<UiInput>,
    cwd: PathBuf,
    session_dir: Option<PathBuf>,
    cursor: Option<String>,
    limit: Option<u64>,
) -> String {
    static CATALOG_FETCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let client = client.clone();
    let id = format!(
        "daemon_catalog-{}",
        CATALOG_FETCH_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1
    );
    let request_id = id.clone();
    tokio::spawn(async move {
        let saved = client
            .request_supervisor_with_id(
                DaemonCommand::ListSavedSessions {
                    id: None,
                    cwd: Some(cwd.to_string_lossy().to_string()),
                    session_dir: session_dir.map(|dir| dir.to_string_lossy().to_string()),
                    active_session_id: None,
                    scope: Value::Null,
                    limit,
                    cursor: cursor.clone(),
                    rest: serde_json::Map::default(),
                },
                &request_id,
                saved_catalog_timeout_ms(),
            )
            .await;
        let input = match saved {
            Ok(response) if response.success => {
                let data = response.data.unwrap_or_default();
                UiInput::SavedLoaded {
                    sessions: data
                        .get("sessions")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                    more: data
                        .get("nextCursor")
                        .and_then(Value::as_str)
                        .map(|next| SavedMore {
                            remaining: data
                                .get("remaining")
                                .and_then(Value::as_u64)
                                .unwrap_or_default(),
                            cursor: next.to_string(),
                        }),
                    continued: cursor.is_some(),
                }
            }
            Ok(response) => UiInput::SavedFailed {
                error: response.error.unwrap_or_else(|| "unknown error".into()),
            },
            Err(error) => UiInput::SavedFailed {
                error: error.to_string(),
            },
        };
        let _ = ui_tx.send(input);
    });
    id
}

pub async fn run_agents_view(
    options: AgentsViewOptions,
    ui: AgentsViewUiMode,
    link: Option<AgentsViewLink>,
) -> Result<AgentsViewRun> {
    let owns_terminal = matches!(ui, AgentsViewUiMode::Terminal);
    let surface_mounted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mounted = std::sync::Arc::clone(&surface_mounted);
    match run_agents_view_surface(options, ui, link, mounted).await {
        Ok(run) => Ok(run),
        Err(error) => {
            if owns_terminal
                && (surface_mounted.load(std::sync::atomic::Ordering::SeqCst)
                    || crate::altscreen::active())
            {
                crate::exit_restore::restore_terminal();
            }
            Err(error)
        }
    }
}

async fn run_agents_view_surface(
    options: AgentsViewOptions,
    ui: AgentsViewUiMode,
    mut link: Option<AgentsViewLink>,
    surface_mounted: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<AgentsViewRun> {
    crossterm::style::force_color_output(true);
    let session_activity = link
        .as_mut()
        .map(|link| std::mem::take(&mut link.session_activity))
        .unwrap_or_default();
    let persistent_shells = link
        .as_mut()
        .map(|link| std::mem::take(&mut link.persistent_shells))
        .unwrap_or_default();
    let mut activity_fetch = link.as_mut().and_then(|link| link.activity_fetch.take());
    let (client, mut events, roster, saved) = match open_roster_link(&options, link).await {
        Ok(open) => open,
        Err(error) => {
            if matches!(ui, AgentsViewUiMode::Terminal) {
                crate::exit_restore::restore_terminal();
            }
            return Err(error);
        }
    };

    let exit_guard = crate::exit_guard::ExitGuard::new();
    let mut mode = AgentsViewMode::new(options.clone());
    mode.exit_guard = exit_guard.clone();

    mode.roster = roster;
    mode.saved = saved.sessions;
    mode.saved_catalog_loaded = saved.loaded;
    mode.saved_more = saved.more;
    mode.session_activity = session_activity;
    mode.persistent_shells = persistent_shells;
    mode.rebuild_rows();
    mode.refresh_incident_notices();

    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiInput>();
    let _surface_restore = crate::exit_restore::SurfaceRestore::armed();
    let mut renderer = Renderer::setup(
        ui,
        ui_tx.clone(),
        exit_guard.clone(),
        &surface_mounted,
        options.show_hardware_cursor,
    )?;
    renderer.draw(&mut mode);
    let cwd = mode.options.cwd.clone();
    let session_dir = mode.options.session_dir.clone();
    while events.try_recv().is_ok() {}
    let mut catalog_request = (!mode.saved_catalog_loaded).then(|| {
        spawn_saved_catalog_fetch(
            &client,
            ui_tx.clone(),
            cwd.clone(),
            session_dir.clone(),
            None,
            Some(SAVED_CATALOG_PAGE_FILES),
        )
    });
    let mut heartbeat_generation: u64 = 1;
    heartbeats::spawn_heartbeat_catalog_fetch(&client, ui_tx.clone(), heartbeat_generation);
    if client.supports_server_capability(persistent_shells::CAPABILITY) {
        persistent_shells::spawn_list_fetch(&client, ui_tx.clone());
    }
    let mut shells_fetch_at: Option<tokio::time::Instant> = None;
    if activity_fetch.is_none() {
        activity_fetch = Some(session_activity::spawn_session_activity_fetch(
            &client,
            mode.live_session_ids(),
        ));
    }
    let mut activity_fetch_at: Option<tokio::time::Instant> = None;
    if catalog_request.is_none() {
        mode.settle_carried_anchor();
    }
    let mut pending: Vec<UiInput> = Vec::new();
    let mut last_pulse = tokio::time::Instant::now();
    let mut incident_poll_at = tokio::time::Instant::now()
        + Duration::from_millis(crate::incident_notices::INCIDENT_NOTICE_POLL_INTERVAL_MS);
    let mut saved_flush: Option<tokio::time::Instant> = None;
    let mut action_dispatches: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    let mut wait_render_deadline: Option<tokio::time::Instant> = None;
    let mut wait_render_baseline: usize = 0;

    while mode.running {
        let mut redraw = false;
        let mut barrier_holds = false;
        if wait_render_deadline.is_some() {
            if let Some(index) = pending.iter().position(is_daemon_answer) {
                let input = pending.remove(index);
                pending.insert(0, input);
            }
        }
        while let Some(UiInput::WaitRender { needle, timeout_ms }) = pending.first() {
            let needle = needle.clone();
            let timeout_ms = *timeout_ms;
            let frames = renderer.headless_frames();
            if let Some(deadline) = wait_render_deadline {
                let satisfied = frames.is_some_and(|frames| {
                    frames
                        .get(wait_render_baseline..)
                        .unwrap_or_default()
                        .iter()
                        .any(|frame| frame.contains(&needle))
                });
                if satisfied {
                    wait_render_deadline = None;
                    pending.remove(0);
                    continue;
                }
                if tokio::time::Instant::now() > deadline {
                    wait_render_deadline = None;
                    pending.remove(0);
                    mode.set_status("timed out waiting for the headless render condition");
                    redraw = true;
                    continue;
                }
            } else {
                let holds_now = frames.is_some_and(|frames| {
                    frames.last().is_some_and(|frame| frame.contains(&needle))
                });
                if holds_now {
                    pending.remove(0);
                    continue;
                }
                wait_render_baseline = frames.map_or(0, <[String]>::len);
                wait_render_deadline =
                    Some(tokio::time::Instant::now() + Duration::from_millis(timeout_ms));
            }
            barrier_holds = true;
            break;
        }
        let popped = if barrier_holds {
            None
        } else {
            first_input(&mut pending)
        };
        if let Some(input) = popped {
            match input {
                UiInput::Key(key) => {
                    mode.handle_key(&key);
                    mode.materialize_composer_autocomplete();
                    if let Some(action) = mode.take_delete_action() {
                        action_dispatches.push(spawn_delete_dispatch(
                            &client,
                            ui_tx.clone(),
                            action,
                        ));
                    }
                    if let Some(rename) = mode.pending_rename.take() {
                        action_dispatches.push(spawn_rename_dispatch(
                            &client,
                            ui_tx.clone(),
                            rename,
                        ));
                    }
                    if let Some(request) = mode.pending_reply.take() {
                        action_dispatches.push(spawn_reply_dispatch(
                            &client,
                            ui_tx.clone(),
                            request,
                        ));
                    }
                    if let Some(request) = mode.pending_kill.take() {
                        action_dispatches.push(spawn_kill_dispatch(
                            &client,
                            ui_tx.clone(),
                            request,
                        ));
                    }
                    if let Some((key, active_session_id)) = mode.pending_headline.take() {
                        spawn_headline_fetch(&client, ui_tx.clone(), key, active_session_id);
                    }
                }
                UiInput::Mouse(event) => {
                    mode.handle_mouse(&event);
                }
                UiInput::Paste(text) => {
                    mode.handle_paste(&text);
                }
                UiInput::Notify(notify) => notify.notify_one(),
                UiInput::Resize | UiInput::Settled | UiInput::WaitRender { .. } => {}
                UiInput::DeleteResult {
                    message,
                    tone,
                    deleted_saved_path,
                } => {
                    mode.delete_result(&message, tone, deleted_saved_path);
                    if shells_fetch_at.is_some() {
                        shells_fetch_at = Some(tokio::time::Instant::now());
                    }
                }
                UiInput::RenameResult { rename, outcome } => {
                    mode.rename_result(rename, outcome);
                }
                UiInput::HeadlineResult { key, result } => {
                    mode.headline_result(&key, result);
                }
                UiInput::ReplyProgress(text) => {
                    mode.set_status(&text);
                }
                UiInput::ReplyResult { key, outcome } => {
                    mode.reply_result(&key, outcome);
                }
                UiInput::KillResult { key, outcome } => {
                    mode.kill_result(&key, outcome);
                }
                UiInput::SavedLoaded {
                    sessions,
                    more,
                    continued,
                } => {
                    mode.drop_saved_stream();
                    saved_flush = None;
                    catalog_request = None;
                    if continued {
                        mode.upsert_saved(sessions);
                    } else {
                        mode.apply_saved_loaded(sessions);
                    }
                    if mode
                        .status_text()
                        .is_some_and(|status| status.starts_with("Saved sessions unavailable"))
                    {
                        mode.status = None;
                    }
                    mode.rebuild_rows();
                    mode.finish_saved_page(more);
                }
                UiInput::SavedFailed { error } => {
                    mode.drop_saved_stream();
                    saved_flush = None;
                    catalog_request = None;
                    mode.settle_anchor_wait_on_saved_failure();
                    mode.saved_fetch_failed = true;
                    mode.set_status_tone(
                        &format!("Saved sessions unavailable: {error}"),
                        StatusTone::Error,
                    );
                }
                UiInput::HeartbeatsLoaded {
                    generation,
                    heartbeats,
                } => {
                    if generation == heartbeat_generation {
                        mode.heartbeats = heartbeats;
                    }
                }
                UiInput::PersistentShellsLoaded(data) => {
                    if let Some(data) = data {
                        mode.apply_persistent_shells(data);
                    }
                    shells_fetch_at = Some(
                        tokio::time::Instant::now() + crate::interactive::ACTIVITY_POLL_INTERVAL,
                    );
                }
                UiInput::PersistentShellTail {
                    id,
                    generation,
                    outcome,
                } => {
                    if let Some(view) = mode
                        .shell_view
                        .as_mut()
                        .filter(|view| view.detail_id().as_deref() == Some(id.as_str()))
                    {
                        match outcome {
                            Ok(tail) => view.set_output(&id, &tail, generation),
                            Err(error) => view.set_error(error, true, Some(generation)),
                        }
                    }
                }
                UiInput::PersistentShellKilled { id, outcome } => match outcome {
                    Ok(()) => {
                        if shells_fetch_at.is_some() {
                            shells_fetch_at = Some(tokio::time::Instant::now());
                        }
                    }
                    Err(error) => {
                        if let Some(view) = mode
                            .shell_view
                            .as_mut()
                            .filter(|view| view.detail_id().as_deref() == Some(id.as_str()))
                        {
                            view.set_error(error, false, None);
                        }
                    }
                },
                UiInput::SessionActivityLoaded(reads) => {
                    mode.apply_session_activity(reads);
                    activity_fetch_at = Some(
                        tokio::time::Instant::now() + crate::interactive::ACTIVITY_POLL_INTERVAL,
                    );
                }
                UiInput::Done => mode.running = false,
            }
            if let Some(action) = mode.pending_shell_action.take() {
                action_dispatches.extend(persistent_shells::spawn_action(
                    &client,
                    ui_tx.clone(),
                    action,
                ));
            }
            if !mode.running {
                break;
            }
            redraw = true;
        } else {
            let flush_at = saved_flush;
            let shells_at = shells_fetch_at;
            let status_at = mode.status_expiry(std::time::Instant::now());
            tokio::select! {
                    maybe_event = events.recv() => {
                        match maybe_event {
                            Some(DaemonClientEvent::RosterUpdate { changed, removed, resync }) => {
                                mode.apply_roster_update(changed, removed, resync);
                                redraw = true;
                            }
                            Some(DaemonClientEvent::SessionListItem { session, request_id }) => {
                                if catalog_request.as_deref() == Some(request_id.as_str()) {
                                    mode.buffer_saved_stream_item(session);
                                    if saved_flush.is_none() {
                                        saved_flush = Some(
                                            tokio::time::Instant::now()
                                                + Duration::from_millis(
                                                    SAVED_CATALOG_RECONCILE_INTERVAL_MS,
                                                ),
                                        );
                                    }
                                }
                            }
                            Some(DaemonClientEvent::HeartbeatsChanged) => {
                                heartbeat_generation += 1;
                                heartbeats::spawn_heartbeat_catalog_fetch(
                                    &client,
                                    ui_tx.clone(),
                                    heartbeat_generation,
                                );
                            }
                            Some(_) => {}
                            None => {
                                mode.set_status_tone("the daemon connection closed",
                                    StatusTone::Error
            );
                                mode.running = false;
                                redraw = true;
                            }
                        }
                    }
                    maybe_input = ui_rx.recv() => {
                        if let Some(input) = maybe_input {
                            pending.push(input);
                            continue;
                        }
                    }
                    result = async {
                        match activity_fetch.as_mut() {
                            Some(fetch) => fetch.await,
                            None => std::future::pending().await,
                        }
                    } => {
                        activity_fetch = None;
                        if let Ok(reads) = result {
                            pending.push(UiInput::SessionActivityLoaded(reads));
                        } else {
                            activity_fetch_at = Some(
                                tokio::time::Instant::now() + crate::interactive::ACTIVITY_POLL_INTERVAL,
                            );
                        }
                        continue;
                    }
                    () = tokio::time::sleep_until(last_pulse + Duration::from_millis(PULSE_INTERVAL_MS)),
                        if mode.rows.iter().any(|row| row.section == Section::Running) => {}
                    () = async {
                        match flush_at {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    } => {
                        if mode.flush_saved_stream() {
                            redraw = true;
                        }
                        saved_flush = None;
                    }
                    () = async {
                        match shells_at {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    } => {
                        shells_fetch_at = None;
                        persistent_shells::spawn_list_fetch(&client, ui_tx.clone());
                    }
                    () = async {
                        match activity_fetch_at {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    } => {
                        activity_fetch_at = None;
                        activity_fetch = Some(session_activity::spawn_session_activity_fetch(
                            &client,
                            mode.live_session_ids(),
                        ));
                    }
                    () = tokio::time::sleep_until(incident_poll_at) => {}
                    () = async {
                        match wait_render_deadline {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    } => {}
                    () = async {
                        match status_at.map(tokio::time::Instant::from_std) {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    } => {}
                }
        }
        redraw |= mode.expire_status(std::time::Instant::now());
        redraw |= advance_running_pulse(&mut mode, &mut last_pulse, tokio::time::Instant::now());
        if tokio::time::Instant::now() >= incident_poll_at {
            incident_poll_at = tokio::time::Instant::now()
                + Duration::from_millis(crate::incident_notices::INCIDENT_NOTICE_POLL_INTERVAL_MS);
            redraw |= mode.refresh_incident_notices();
        }
        if mode.take_saved_fetch_rearm() {
            catalog_request = Some(spawn_saved_catalog_fetch(
                &client,
                ui_tx.clone(),
                cwd.clone(),
                session_dir.clone(),
                None,
                Some(SAVED_CATALOG_PAGE_FILES),
            ));
            mode.drop_saved_stream();
            saved_flush = None;
        }
        if catalog_request.is_none() {
            if let Some((cursor, limit)) = mode.next_saved_fetch() {
                mode.saved_page_requested = false;
                catalog_request = Some(spawn_saved_catalog_fetch(
                    &client,
                    ui_tx.clone(),
                    cwd.clone(),
                    session_dir.clone(),
                    Some(cursor),
                    limit,
                ));
            }
        }
        if redraw {
            renderer.draw(&mut mode);
        }
    }

    let handing_off = mode.opened.is_some();
    let terminal_exit = matches!(renderer, Renderer::Terminal { .. }) && !handing_off;
    let frames = renderer.finish(mode.opened.is_some());
    {
        let client = client.clone();
        tokio::spawn(async move {
            let _ = client
                .request(DaemonCommand::RosterUnsubscribe {
                    id: None,
                    rest: serde_json::Map::default(),
                })
                .await;
        });
    }
    let opened = mode.opened.take();
    if handing_off {
        exit_guard.cancel();
    }
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    for dispatch in action_dispatches {
        let _ = tokio::time::timeout_at(deadline, dispatch).await;
    }
    for input in std::mem::take(&mut pending)
        .into_iter()
        .chain(std::iter::from_fn(|| ui_rx.try_recv().ok()))
    {
        match input {
            UiInput::DeleteResult {
                message,
                tone,
                deleted_saved_path,
            } => {
                mode.delete_result(&message, tone, deleted_saved_path);
            }
            UiInput::RenameResult { rename, outcome } => {
                mode.rename_result(rename, outcome);
            }
            UiInput::HeadlineResult { key, result } => {
                mode.headline_result(&key, result);
            }
            UiInput::ReplyProgress(text) => {
                mode.set_status(&text);
            }
            UiInput::ReplyResult { key, outcome } => {
                mode.reply_result(&key, outcome);
            }
            UiInput::KillResult { key, outcome } => {
                mode.kill_result(&key, outcome);
            }
            UiInput::SessionActivityLoaded(reads) => {
                mode.apply_session_activity(reads);
            }
            _ => {}
        }
    }
    if terminal_exit {
        exit_guard.arm_for_exit();
    }
    let link = if opened.is_some() {
        Some(AgentsViewLink {
            client,
            events,
            saved: SavedCatalog {
                sessions: mode.saved.clone(),
                loaded: mode.saved_catalog_loaded,
                more: mode.saved_more.clone(),
            },
            session_activity: std::mem::take(&mut mode.session_activity),
            persistent_shells: std::mem::take(&mut mode.persistent_shells),
            activity_fetch,
        })
    } else {
        client.close();
        None
    };
    Ok(AgentsViewRun {
        link,
        outcome: AgentsViewOutcome {
            selection: opened.as_ref().map(|row| row.selection.clone()),
            frames,
            query: (!mode.query.is_empty()).then(|| mode.query.clone()),
            scope_popped: mode.scope_popped,
            scope_dropped: mode.scope_dropped,
            scope_back: mode.scope_back,
            expanded_ancestors: opened
                .as_ref()
                .map(|row| row.expanded_ancestors.clone())
                .unwrap_or_default(),
            selected_row_identity: opened.as_ref().map(|row| row.selected_row_identity.clone()),
            selected_key: opened.as_ref().map(|row| row.selected_key.clone()),
            opened_rlm_depth: opened.as_ref().and_then(|row| row.rlm_depth),
            opened_has_children: opened.as_ref().is_some_and(|row| row.has_children),
            opened_cwd: opened
                .as_ref()
                .and_then(|row| row.cwd.clone())
                .map(std::path::PathBuf::from),
            status_message: opened.as_ref().and_then(|row| row.status_message.clone()),
            panel: opened.as_ref().and_then(|row| row.panel.clone()),
            actions: std::mem::take(&mut mode.actions),
            incident_notice_state: mode.incident_notice_state,
        },
    })
}

fn advance_running_pulse(
    mode: &mut AgentsViewMode,
    last_pulse: &mut tokio::time::Instant,
    now: tokio::time::Instant,
) -> bool {
    if mode.rows.iter().any(|row| row.section == Section::Running)
        && now.duration_since(*last_pulse) >= Duration::from_millis(PULSE_INTERVAL_MS)
    {
        *last_pulse = now;
        mode.pulse = mode.pulse.wrapping_add(1);
        true
    } else {
        false
    }
}

fn is_daemon_answer(input: &UiInput) -> bool {
    matches!(
        input,
        UiInput::SavedLoaded { .. }
            | UiInput::SavedFailed { .. }
            | UiInput::DeleteResult { .. }
            | UiInput::RenameResult { .. }
            | UiInput::HeadlineResult { .. }
            | UiInput::ReplyProgress(_)
            | UiInput::ReplyResult { .. }
            | UiInput::KillResult { .. }
            | UiInput::HeartbeatsLoaded { .. }
            | UiInput::PersistentShellsLoaded(_)
            | UiInput::PersistentShellTail { .. }
            | UiInput::PersistentShellKilled { .. }
            | UiInput::SessionActivityLoaded(_)
    )
}

fn first_input(pending: &mut Vec<UiInput>) -> Option<UiInput> {
    if pending.is_empty() {
        None
    } else {
        Some(pending.remove(0))
    }
}

#[cfg(test)]
mod tests;
