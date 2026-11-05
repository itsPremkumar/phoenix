//! One-shot UDP discovery compatible with Alpha's peer beacon format.
//!
//! Alpha-compatible discovery: a lifecycle-managed UDP responder and a bounded
//! on-demand broadcast probe. Both paths sanitize public cards and persist through
//! the primary SurrealDB peer repository and capability ledger.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

pub(crate) const DISCOVERY_PORT: u16 = 8743;
const MAX_DATAGRAM_BYTES: usize = 65_507;
const MAX_DISCOVERED_PEERS: usize = 64;
const DISCOVERY_WINDOW: Duration = Duration::from_secs(3);
const RESPONDER_BROADCAST_INTERVAL: Duration = Duration::from_secs(8);
const RESPONDER_PEER_REFRESH: Duration = Duration::from_secs(30);
const MAX_RESPONDER_TRACKED_PEERS: usize = 512;
const MAX_PERSISTED_PEERS: usize = 500;
const MDNS_SERVICE_TYPE: &str = "_alpha._tcp.local.";

/// Process-local health for the lifecycle-managed LAN responder.
#[derive(Default)]
pub struct PeerDiscoveryRuntime {
    enabled: AtomicBool,
    running: AtomicBool,
    packets_received: AtomicU64,
    cards_persisted: AtomicU64,
    last_error: RwLock<Option<String>>,
    mdns_enabled: AtomicBool,
    mdns_running: AtomicBool,
    mdns_cards_persisted: AtomicU64,
    mdns_last_error: RwLock<Option<String>>,
}

impl PeerDiscoveryRuntime {
    pub(crate) fn snapshot(&self) -> Value {
        json!({
            "enabled": self.enabled.load(Ordering::Relaxed),
            "running": self.running.load(Ordering::Relaxed),
            "packets_received": self.packets_received.load(Ordering::Relaxed),
            "cards_persisted": self.cards_persisted.load(Ordering::Relaxed),
            "last_error": self.last_error.read().ok().and_then(|error| error.as_ref().cloned()),
            "port": DISCOVERY_PORT,
            "mode": "lifecycle-responder-and-on-demand-broadcast",
        })
    }

    fn set_error(&self, error: Option<String>) {
        if let Ok(mut last_error) = self.last_error.write() {
            *last_error = error;
        }
    }

    pub(crate) fn mdns_snapshot(&self) -> Value {
        let enabled = self.mdns_enabled.load(Ordering::Relaxed);
        json!({
            "available": true,
            "enabled": enabled,
            "running": self.mdns_running.load(Ordering::Relaxed),
            "cards_persisted": self.mdns_cards_persisted.load(Ordering::Relaxed),
            "service_type": MDNS_SERVICE_TYPE,
            "last_error": self.mdns_last_error.read().ok().and_then(|error| error.as_ref().cloned()),
        })
    }

    fn set_mdns_error(&self, error: Option<String>) {
        if let Ok(mut last_error) = self.mdns_last_error.write() {
            *last_error = error;
        }
    }
}

/// Starts the opt-in DNS-SD publisher/browser. mDNS is a local-network
/// rendezvous mechanism only: discovered peers still require normal pairing.
pub(crate) fn start_mdns(state: crate::AppState) {
    let runtime = state.peer_discovery_runtime.clone();
    let enabled = state.config.peer_network.enabled
        && state.config.peer_network.mdns_enabled
        && state.config.database.engine == phoenix_config::DatabaseEngine::Surreal
        && state.peer_repository.is_some()
        && state.capability_ledger.is_some();
    runtime.mdns_enabled.store(enabled, Ordering::Relaxed);
    if !enabled {
        let reason = if !state.config.peer_network.enabled {
            "peer_network.enabled is false"
        } else if !state.config.peer_network.mdns_enabled {
            "peer_network.mdns_enabled is false"
        } else {
            "mDNS peer discovery requires SurrealDB peer and capability repositories"
        };
        runtime.set_mdns_error(Some(reason.into()));
        return;
    }
    if tokio::runtime::Handle::try_current().is_err() {
        runtime.set_mdns_error(Some(
            "the API runtime is unavailable for mDNS discovery".into(),
        ));
        return;
    }
    let weak_runtime = Arc::downgrade(&runtime);
    let peer_repository = state.peer_repository.clone().expect("checked above");
    let capability_ledger = state.capability_ledger.clone().expect("checked above");
    drop(runtime);
    tokio::spawn(async move {
        let local_card = match super::peer_network::card_json(&state).await {
            Ok(card) => card,
            Err(response) => {
                if let Some(runtime) = weak_runtime.upgrade() {
                    runtime.set_mdns_error(Some(format!(
                        "could not build the local Agent Card: HTTP {}",
                        response.status()
                    )));
                }
                return;
            }
        };
        drop(state);
        mdns_loop(local_card, peer_repository, capability_ledger, weak_runtime).await;
    });
}

async fn mdns_loop(
    local_card: Value,
    peer_repository: Arc<dyn phoenix_storage_surrealdb::PeerRepository>,
    capability_ledger: Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    weak_runtime: std::sync::Weak<PeerDiscoveryRuntime>,
) {
    let mut backoff = Duration::from_secs(2);
    loop {
        if weak_runtime.upgrade().is_none() {
            return;
        }
        let session_started = Instant::now();
        mdns_session(
            local_card.clone(),
            peer_repository.clone(),
            capability_ledger.clone(),
            weak_runtime.clone(),
        )
        .await;
        let Some(runtime) = weak_runtime.upgrade() else {
            return;
        };
        runtime.mdns_running.store(false, Ordering::Relaxed);
        if session_started.elapsed() >= Duration::from_secs(30) {
            backoff = Duration::from_secs(2);
        }
        tracing::warn!(
            retry_seconds = backoff.as_secs(),
            "Phoenix mDNS adapter stopped; retrying"
        );
        drop(runtime);
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn mdns_session(
    local_card: Value,
    peer_repository: Arc<dyn phoenix_storage_surrealdb::PeerRepository>,
    capability_ledger: Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    weak_runtime: std::sync::Weak<PeerDiscoveryRuntime>,
) {
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(daemon) => daemon,
        Err(error) => {
            if let Some(runtime) = weak_runtime.upgrade() {
                runtime.set_mdns_error(Some(format!(
                    "could not initialize the mDNS daemon: {error}"
                )));
            }
            return;
        }
    };
    let receiver = match daemon.browse(MDNS_SERVICE_TYPE) {
        Ok(receiver) => receiver,
        Err(error) => {
            if let Some(runtime) = weak_runtime.upgrade() {
                runtime.set_mdns_error(Some(format!(
                    "could not browse {MDNS_SERVICE_TYPE}: {error}"
                )));
            }
            let _ = daemon.shutdown();
            return;
        }
    };
    let monitor = match daemon.monitor() {
        Ok(monitor) => monitor,
        Err(error) => {
            if let Some(runtime) = weak_runtime.upgrade() {
                runtime.set_mdns_error(Some(format!("could not monitor the mDNS daemon: {error}")));
            }
            let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
            let _ = daemon.shutdown();
            return;
        }
    };
    let service = match local_mdns_service(&local_card) {
        Ok(service) => service,
        Err(error) => {
            if let Some(runtime) = weak_runtime.upgrade() {
                runtime.set_mdns_error(Some(error));
            }
            let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
            let _ = daemon.shutdown();
            return;
        }
    };
    let fullname = service.get_fullname().to_owned();
    if let Err(error) = daemon.register(service) {
        if let Some(runtime) = weak_runtime.upgrade() {
            runtime.set_mdns_error(Some(format!(
                "could not publish the Phoenix mDNS service: {error}"
            )));
        }
        let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
        let _ = daemon.shutdown();
        return;
    }

    let local_id = local_card
        .get("agent_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut persisted_at = HashMap::<String, Instant>::new();
    let mut health = tokio::time::interval(Duration::from_secs(10));
    health.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if let Some(runtime) = weak_runtime.upgrade() {
        runtime.mdns_running.store(true, Ordering::Relaxed);
        runtime.set_mdns_error(None);
    }
    loop {
        tokio::select! {
            event = monitor.recv_async() => {
                let Some(runtime) = weak_runtime.upgrade() else { break; };
                match event {
                    Ok(mdns_sd::DaemonEvent::Error(error)) => {
                        runtime.set_mdns_error(Some(format!("mDNS daemon error: {error}")));
                    }
                    Ok(_) => {}
                    Err(error) => {
                        runtime.set_mdns_error(Some(format!("mDNS daemon monitor closed: {error}")));
                        break;
                    }
                }
            }
            event = receiver.recv_async() => {
                let Some(runtime) = weak_runtime.upgrade() else { break; };
                let Ok(event) = event else {
                    runtime.mdns_running.store(false, Ordering::Relaxed);
                    runtime.set_mdns_error(Some("the mDNS browser event channel closed".into()));
                    break;
                };
                if let mdns_sd::ServiceEvent::ServiceResolved(service) = event {
                    let Some(card) = card_from_mdns_service(&service, local_id.as_deref()) else { continue; };
                    let peer_id = card["agent_id"].as_str().unwrap_or_default().to_owned();
                    let now = Instant::now();
                    if persisted_at.get(&peer_id).is_some_and(|last| now.duration_since(*last) < RESPONDER_PEER_REFRESH) {
                        continue;
                    }
                    match persist_discovered_card_with(&peer_repository, &capability_ledger, &card).await {
                        Ok(true) => {
                            if persisted_at.len() >= MAX_RESPONDER_TRACKED_PEERS {
                                if let Some(oldest) = persisted_at.iter().min_by_key(|(_, at)| **at).map(|(id, _)| id.clone()) {
                                    persisted_at.remove(&oldest);
                                }
                            }
                            persisted_at.insert(peer_id, now);
                            runtime.mdns_cards_persisted.fetch_add(1, Ordering::Relaxed);
                            runtime.set_mdns_error(None);
                        }
                        Ok(false) => { persisted_at.insert(peer_id, now); }
                        Err(error) => runtime.set_mdns_error(Some(error)),
                    }
                }
            }
            _ = health.tick() => {
                if weak_runtime.upgrade().is_none() { break; }
            }
        }
    }
    if let Some(runtime) = weak_runtime.upgrade() {
        runtime.mdns_running.store(false, Ordering::Relaxed);
    }
    let _ = daemon.unregister(&fullname);
    let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
    let _ = daemon.shutdown();
}

fn local_mdns_service(card: &Value) -> Result<mdns_sd::ServiceInfo, String> {
    let agent_id = card
        .get("agent_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "local Agent Card has no installation identity for mDNS".to_owned())?;
    let url = card
        .get("url")
        .and_then(Value::as_str)
        .and_then(|value| url::Url::parse(value).ok())
        .ok_or_else(|| "local Agent Card has no valid HTTP URL for mDNS".to_owned())?;
    let port = url
        .port_or_known_default()
        .filter(|port| *port > 0)
        .ok_or_else(|| "local Agent Card HTTP URL has no valid TCP port for mDNS".to_owned())?;
    let suffix =
        hex::encode(<sha2::Sha256 as sha2::Digest>::digest(agent_id.as_bytes()))[..12].to_owned();
    let websocket_scheme = card
        .get("websocket_url")
        .and_then(Value::as_str)
        .and_then(|value| url::Url::parse(value).ok())
        .map(|url| url.scheme().to_owned())
        .filter(|scheme| matches!(scheme.as_str(), "ws" | "wss"))
        .unwrap_or_else(|| "ws".to_owned());
    let version = card
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 180 && !value.chars().any(char::is_control))
        .unwrap_or("unknown");
    let name = card
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| {
            !value.trim().is_empty() && value.len() <= 120 && !value.chars().any(char::is_control)
        })
        .unwrap_or("Phoenix");
    let properties = [
        ("agent_id", agent_id),
        ("name", name),
        ("protocol", "alpha-a2a"),
        ("version", version),
        ("scheme", url.scheme()),
        ("websocket_scheme", websocket_scheme.as_str()),
    ];
    mdns_sd::ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &format!("Phoenix-{suffix}"),
        &format!("phoenix-{suffix}.local."),
        "",
        port,
        &properties[..],
    )
    .map(mdns_sd::ServiceInfo::enable_addr_auto)
    .map_err(|error| format!("could not construct the Phoenix mDNS service: {error}"))
}

fn card_from_mdns_service(
    service: &mdns_sd::ResolvedService,
    local_id: Option<&str>,
) -> Option<Value> {
    if !service.is_valid() || service.ty_domain != MDNS_SERVICE_TYPE || service.port == 0 {
        return None;
    }
    let agent_id = service.get_property_val_str("agent_id")?;
    if service.get_property_val_str("protocol")? != "alpha-a2a" {
        return None;
    }
    // Alpha's card contract and Phoenix URL policy are IPv4-compatible. Ignore
    // link-local IPv6 scope identifiers rather than constructing ambiguous URLs.
    let address = service.get_addresses_v4().into_iter().next()?;
    let scheme = service
        .get_property_val_str("scheme")
        .filter(|scheme| matches!(*scheme, "http" | "https"))
        .unwrap_or("http");
    let websocket_scheme = service
        .get_property_val_str("websocket_scheme")
        .filter(|scheme| matches!(*scheme, "ws" | "wss"))
        .unwrap_or(if scheme == "https" { "wss" } else { "ws" });
    let raw = json!({
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "agent_id": agent_id,
        "name": service.get_property_val_str("name").unwrap_or_else(|| service.fullname.split('.').next().unwrap_or(agent_id)),
        "description": "Discovered through local DNS-SD",
        "version": service.get_property_val_str("version").unwrap_or("unknown"),
        "url": format!("{scheme}://{address}:{}", service.port),
        "websocket_url": format!("{websocket_scheme}://{address}:{}/api/peer-network/ws", service.port),
        "preferred_transport": "HTTP",
        "capabilities": [],
        "supports": ["http", "websocket", "mdns-discovery"],
        "pairing_required": true,
    });
    sanitize_card(&raw, local_id, "mdns")
}

/// Start an Alpha-compatible UDP responder for the lifetime of the API runtime.
/// Socket bind failures are observable and retried with bounded exponential backoff.
pub(crate) fn start_responder(state: crate::AppState) {
    let runtime = state.peer_discovery_runtime.clone();
    let enabled = state.config.peer_network.enabled
        && state.config.database.engine == phoenix_config::DatabaseEngine::Surreal
        && state.peer_repository.is_some()
        && state.capability_ledger.is_some();
    runtime.enabled.store(enabled, Ordering::Relaxed);
    if !enabled {
        let reason = if !state.config.peer_network.enabled {
            "peer_network.enabled is false"
        } else {
            "UDP peer discovery requires SurrealDB peer and capability repositories"
        };
        runtime.set_error(Some(reason.into()));
        return;
    }
    if tokio::runtime::Handle::try_current().is_err() {
        runtime.set_error(Some(
            "the API runtime is unavailable for the UDP responder".into(),
        ));
        return;
    }
    let weak_runtime = Arc::downgrade(&runtime);
    let peer_repository = state.peer_repository.clone().expect("checked above");
    let capability_ledger = state.capability_ledger.clone().expect("checked above");
    drop(runtime);
    tokio::spawn(async move {
        let local_card = match super::peer_network::card_json(&state).await {
            Ok(card) => card,
            Err(response) => {
                if let Some(runtime) = weak_runtime.upgrade() {
                    runtime.set_error(Some(format!(
                        "could not build the local Agent Card: HTTP {}",
                        response.status()
                    )));
                }
                return;
            }
        };
        drop(state);
        responder_loop(local_card, peer_repository, capability_ledger, weak_runtime).await;
    });
}

async fn responder_loop(
    local_card: Value,
    peer_repository: Arc<dyn phoenix_storage_surrealdb::PeerRepository>,
    capability_ledger: Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    weak_runtime: std::sync::Weak<PeerDiscoveryRuntime>,
) {
    let mut backoff = Duration::from_secs(1);
    loop {
        let Some(runtime) = weak_runtime.upgrade() else {
            return;
        };
        let socket = match UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).await {
            Ok(socket) => socket,
            Err(error) => {
                runtime.running.store(false, Ordering::Relaxed);
                runtime.set_error(Some(format!(
                    "could not bind UDP discovery port {DISCOVERY_PORT}: {error}"
                )));
                tracing::warn!(port = DISCOVERY_PORT, error = %error, "Phoenix peer discovery responder bind failed; retrying");
                drop(runtime);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
                continue;
            }
        };
        if let Err(error) = socket.set_broadcast(true) {
            runtime.running.store(false, Ordering::Relaxed);
            runtime.set_error(Some(format!(
                "could not enable UDP discovery broadcast: {error}"
            )));
            drop(runtime);
            drop(socket);
            tokio::time::sleep(backoff).await;
            continue;
        }
        backoff = Duration::from_secs(1);
        runtime.running.store(true, Ordering::Relaxed);
        runtime.set_error(None);
        let local_id = local_card
            .get("agent_id")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let response = match serde_json::to_vec(&discovery_beacon(&local_card)) {
            Ok(response) if response.len() <= MAX_DATAGRAM_BYTES => response,
            _ => {
                runtime.running.store(false, Ordering::Relaxed);
                runtime.set_error(Some(
                    "local discovery card exceeds the UDP packet limit or cannot be encoded".into(),
                ));
                drop(runtime);
                drop(socket);
                tokio::time::sleep(backoff).await;
                continue;
            }
        };
        drop(runtime);
        let mut buffer = vec![0_u8; MAX_DATAGRAM_BYTES];
        let mut persisted_at = HashMap::<String, Instant>::new();
        let mut broadcast = tokio::time::interval(RESPONDER_BROADCAST_INTERVAL);
        broadcast.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = broadcast.tick() => {
                    let Some(runtime) = weak_runtime.upgrade() else {
                        break;
                    };
                    if let Err(error) = socket
                        .send_to(&response, ("255.255.255.255", DISCOVERY_PORT))
                        .await
                    {
                        runtime.set_error(Some(format!("could not broadcast UDP discovery beacon: {error}")));
                    }
                }
                received = socket.recv_from(&mut buffer) => {
                    let Some(runtime) = weak_runtime.upgrade() else {
                        break;
                    };
                    let (length, source) = match received {
                        Ok(received) => received,
                        Err(error) => {
                            runtime.running.store(false, Ordering::Relaxed);
                            runtime.set_error(Some(format!("UDP discovery receive failed: {error}")));
                            break;
                        }
                    };
                    runtime.packets_received.fetch_add(1, Ordering::Relaxed);
                    let Some(card) = validate_beacon(&buffer[..length], local_id.as_deref()) else {
                        continue;
                    };
                    // Answer a valid Alpha probe promptly; persistence work must
                    // not hold up the remote installation's response.
                    if let Err(error) = socket.send_to(&response, source).await {
                        runtime.set_error(Some(format!("could not answer UDP discovery probe: {error}")));
                        continue;
                    }
                    let peer_id = card["agent_id"].as_str().unwrap_or_default().to_owned();
                    let now = Instant::now();
                    if persisted_at
                        .get(&peer_id)
                        .is_some_and(|last| now.duration_since(*last) < RESPONDER_PEER_REFRESH)
                    {
                        continue;
                    }
                    match persist_discovered_card_with(
                        &peer_repository,
                        &capability_ledger,
                        &card,
                    )
                    .await
                    {
                        Ok(true) => {
                            if persisted_at.len() >= MAX_RESPONDER_TRACKED_PEERS {
                                if let Some(oldest_peer) = persisted_at
                                    .iter()
                                    .min_by_key(|(_, seen_at)| **seen_at)
                                    .map(|(peer_id, _)| peer_id.clone())
                                {
                                    persisted_at.remove(&oldest_peer);
                                }
                            }
                            persisted_at.insert(peer_id, now);
                            runtime.cards_persisted.fetch_add(1, Ordering::Relaxed);
                            runtime.set_error(None);
                        }
                        Ok(false) => {
                            // Paired peers are intentionally immutable to
                            // unauthenticated discovery beacons.
                            persisted_at.insert(peer_id, now);
                        }
                        Err(error) => runtime.set_error(Some(error)),
                    }
                }
            }
        }
        if let Some(runtime) = weak_runtime.upgrade() {
            runtime.running.store(false, Ordering::Relaxed);
        } else {
            return;
        }
        drop(socket);
        tokio::time::sleep(backoff).await;
    }
}

pub(super) async fn persist_discovered_card(
    state: &crate::AppState,
    card: &Value,
) -> Result<bool, String> {
    let repository = state
        .peer_repository
        .as_ref()
        .ok_or_else(|| "durable peer repository is unavailable".to_owned())?
        .clone();
    let capability_ledger = state
        .capability_ledger
        .as_ref()
        .ok_or_else(|| "durable capability ledger is unavailable".to_owned())?
        .clone();
    persist_discovered_card_with(&repository, &capability_ledger, card).await
}

async fn persist_discovered_card_with(
    peer_repository: &Arc<dyn phoenix_storage_surrealdb::PeerRepository>,
    capability_ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    card: &Value,
) -> Result<bool, String> {
    let peer_id = card
        .get("agent_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "discovered card has no peer identity".to_owned())?;
    let repository = peer_repository.scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER);
    if repository
        .peer_pairing(peer_id)
        .await
        .map_err(|error| error.public_message().to_owned())?
        .is_some_and(|pairing| pairing.state == "paired")
    {
        return Ok(false);
    }
    if repository
        .peer_identity(peer_id)
        .await
        .map_err(|error| error.public_message().to_owned())?
        .is_none()
    {
        let identities = repository
            .list_peer_identities(MAX_PERSISTED_PEERS.saturating_add(2))
            .await
            .map_err(|error| error.public_message().to_owned())?;
        let discovered_count = identities
            .iter()
            .filter(|identity| identity.id != "__phoenix_local_installation__")
            .count();
        if discovered_count >= MAX_PERSISTED_PEERS {
            return Err("the durable peer roster has reached its 500-peer discovery limit".into());
        }
    }
    let ledger = capability_ledger.scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER);
    let name = card.get("name").and_then(Value::as_str).unwrap_or(peer_id);
    let mut addresses = vec![card
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()];
    if let Some(websocket_url) = card.get("websocket_url").and_then(Value::as_str) {
        addresses.push(websocket_url.to_owned());
    }
    let identity = repository
        .upsert_peer_identity(peer_id, name, &addresses)
        .await
        .map_err(|error| error.public_message().to_owned())?;
    let collection = "peer_discovered_card";
    let existing = ledger
        .get(collection, peer_id)
        .await
        .map_err(|error| error.public_message().to_owned())?;
    let first_seen = existing
        .as_ref()
        .and_then(|record| record.body.get("first_seen"))
        .and_then(Value::as_str)
        .unwrap_or(&identity.created_at);
    let source = card.get("source").and_then(Value::as_str).unwrap_or("udp");
    let mut public_card = card.clone();
    if let Some(object) = public_card.as_object_mut() {
        object.remove("source");
        object.remove("trust");
    }
    let body = json!({
        "card": public_card,
        "source": source,
        "trust": "discovered",
        "first_seen": first_seen,
        "last_seen": crate::routes::iso_now(),
    });
    ledger
        .put(
            collection,
            peer_id,
            "discovered",
            body,
            Some(existing.map(|record| record.version).unwrap_or(0)),
        )
        .await
        .map_err(|error| error.public_message().to_owned())?;
    Ok(true)
}

pub(crate) struct DiscoveryResult {
    pub peers: Vec<Value>,
    pub error: Option<String>,
}

pub(crate) async fn discover(local_card: &Value) -> DiscoveryResult {
    let payload = match serde_json::to_vec(&discovery_beacon(local_card)) {
        Ok(payload) if payload.len() <= MAX_DATAGRAM_BYTES => payload,
        Ok(_) => {
            return DiscoveryResult {
                peers: Vec::new(),
                error: Some("the local discovery card exceeds the UDP packet limit".into()),
            }
        }
        Err(_) => {
            return DiscoveryResult {
                peers: Vec::new(),
                error: Some("the local discovery card could not be encoded as JSON".into()),
            }
        }
    };
    let socket = match UdpSocket::bind("0.0.0.0:0").await {
        Ok(socket) => socket,
        Err(error) => {
            return DiscoveryResult {
                peers: Vec::new(),
                error: Some(format!("could not bind the UDP discovery socket: {error}")),
            }
        }
    };
    if let Err(error) = socket.set_broadcast(true) {
        return DiscoveryResult {
            peers: Vec::new(),
            error: Some(format!("could not enable UDP broadcast: {error}")),
        };
    }
    if let Err(error) = socket
        .send_to(&payload, ("255.255.255.255", DISCOVERY_PORT))
        .await
    {
        return DiscoveryResult {
            peers: Vec::new(),
            error: Some(format!("could not send the UDP discovery beacon: {error}")),
        };
    }

    let local_id = local_card.get("agent_id").and_then(Value::as_str);
    let deadline = Instant::now() + DISCOVERY_WINDOW;
    let mut peers = BTreeMap::<String, Value>::new();
    let mut buffer = vec![0_u8; MAX_DATAGRAM_BYTES];
    while peers.len() < MAX_DISCOVERED_PEERS {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let received = tokio::time::timeout(remaining, socket.recv_from(&mut buffer)).await;
        let Ok(Ok((length, _source))) = received else {
            break;
        };
        if let Some(card) = validate_beacon(&buffer[..length], local_id) {
            let agent_id = card["agent_id"].as_str().unwrap_or_default().to_owned();
            peers.insert(agent_id, card);
        }
    }
    DiscoveryResult {
        peers: peers.into_values().collect(),
        error: None,
    }
}

fn discovery_beacon(card: &Value) -> Value {
    json!({
        "type": "alpha-discovery",
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "agent_id": card.get("agent_id"),
        "name": card.get("name"),
        "description": card.get("description"),
        "version": card.get("version"),
        "url": card.get("url"),
        "websocket_url": card.get("websocket_url"),
        "preferred_transport": card.get("preferred_transport"),
        "capabilities": card.get("capabilities").cloned().unwrap_or_else(|| json!([])),
        "supports": card.get("supports").cloned().unwrap_or_else(|| json!(["http", "websocket", "udp-discovery"])),
        "pairing_required": true,
        "issued_at": card.get("issued_at"),
    })
}

fn validate_beacon(data: &[u8], local_id: Option<&str>) -> Option<Value> {
    if data.is_empty() || data.len() > MAX_DATAGRAM_BYTES {
        return None;
    }
    let raw: Value = serde_json::from_slice(data).ok()?;
    if raw.get("type").and_then(Value::as_str) != Some("alpha-discovery") {
        return None;
    }
    sanitize_card(&raw, local_id, "udp")
}

pub(crate) fn sanitize_card(raw: &Value, local_id: Option<&str>, source: &str) -> Option<Value> {
    let object = raw.as_object()?;
    if object.get("protocol").and_then(Value::as_str) != Some("alpha-a2a")
        || object.get("protocol_version").and_then(Value::as_str) != Some("1.0")
    {
        return None;
    }
    let agent_id = object.get("agent_id")?.as_str()?.trim();
    if !super::peer_network::valid_peer_id(agent_id) || local_id == Some(agent_id) {
        return None;
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(agent_id);
    if name.trim().is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return None;
    }
    let url = object.get("url")?.as_str()?.trim();
    if url.len() > 2048 || url.bytes().any(|byte| byte < 0x20) {
        return None;
    }
    let parsed_http = url::Url::parse(url).ok()?;
    super::peer_delivery::validate_peer_url(&parsed_http, &["http", "https"]).ok()?;
    let websocket_url = match object.get("websocket_url").and_then(Value::as_str) {
        Some(raw_url) => {
            if raw_url.len() > 2048 || raw_url.bytes().any(|byte| byte < 0x20) {
                return None;
            }
            let parsed = url::Url::parse(raw_url.trim()).ok()?;
            super::peer_delivery::validate_peer_url(&parsed, &["ws", "wss"]).ok()?;
            Some(raw_url.trim().to_owned())
        }
        None => None,
    };
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 1000 && !value.chars().any(char::is_control))
        .unwrap_or("");
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 64 && !value.chars().any(char::is_control))
        .unwrap_or("unknown");
    let capabilities = bounded_string_list(object.get("capabilities"), 64, 64);
    let skills = bounded_skills(object.get("skills"));
    let supports = bounded_string_list(object.get("supports"), 32, 64);
    Some(json!({
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "card_type": "application/alpha-peer-card+json",
        "agent_id": agent_id,
        "name": name,
        "description": description,
        "version": version,
        "url": url,
        "websocket_url": websocket_url,
        "preferred_transport": object.get("preferred_transport").and_then(Value::as_str).filter(|value| value.len() <= 32 && !value.chars().any(char::is_control)).unwrap_or("HTTP"),
        "capabilities": capabilities,
        "skills": skills,
        "supports": supports,
        "pairing_required": true,
        "issued_at": object.get("issued_at").and_then(Value::as_str).filter(|value| value.len() <= 64),
        "source": source,
        "trust": "discovered",
    }))
}

fn bounded_string_list(value: Option<&Value>, max_items: usize, max_length: usize) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|item| {
            !item.is_empty() && item.len() <= max_length && !item.chars().any(char::is_control)
        })
        .take(max_items)
        .map(str::to_owned)
        .collect()
}

fn bounded_skills(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|skill| match skill {
            Value::String(name)
                if !name.trim().is_empty()
                    && name.len() <= 128
                    && !name.chars().any(char::is_control) =>
            {
                Some(json!(name.trim()))
            }
            Value::Object(skill) => {
                let mut sanitized = serde_json::Map::new();
                for key in ["id", "name", "skill", "description"] {
                    if let Some(value) = skill.get(key).and_then(Value::as_str).filter(|value| {
                        !value.trim().is_empty()
                            && value.len() <= if key == "description" { 512 } else { 128 }
                            && !value.chars().any(char::is_control)
                    }) {
                        sanitized.insert(key.to_owned(), json!(value.trim()));
                    }
                }
                (!sanitized.is_empty()).then_some(Value::Object(sanitized))
            }
            _ => None,
        })
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_beacons_are_sanitized_and_metadata_targets_are_rejected() {
        let local = json!({
            "agent_id": "phoenix-local",
            "name": "Phoenix",
            "url": "http://127.0.0.1:8080",
            "secret": "must-not-be-advertised",
        });
        let beacon = discovery_beacon(&local);
        assert!(beacon.get("secret").is_none());
        assert_eq!(beacon["type"], "alpha-discovery");
        let hostile = json!({
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "agent_id": "alpha-hostile",
            "name": "Hostile",
            "url": "http://169.254.169.254/latest/meta-data",
        });
        assert!(validate_beacon(
            &serde_json::to_vec(&hostile).unwrap(),
            Some("phoenix-local")
        )
        .is_none());
    }

    #[test]
    fn discovered_card_allowlists_fields_and_skips_our_own_identity() {
        let remote = json!({
            "type": "alpha-discovery",
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "agent_id": "alpha-remote",
            "name": "Alpha Remote",
            "description": "peer",
            "version": "1.2",
            "url": "http://192.168.1.8:8080",
            "websocket_url": "ws://192.168.1.8:8080/api/peer-network/ws",
            "capabilities": ["chat", 4],
            "skills": [{"name": "search", "description": "Find public information", "secret": "omit"}],
            "pairing_code": "never-store-this",
        });
        let encoded = serde_json::to_vec(&remote).unwrap();
        let peer = validate_beacon(&encoded, Some("phoenix-local")).unwrap();
        assert_eq!(peer["source"], "udp");
        assert_eq!(peer["capabilities"], json!(["chat"]));
        assert_eq!(
            peer["skills"],
            json!([{"name": "search", "description": "Find public information"}])
        );
        assert!(peer.get("pairing_code").is_none());
        assert!(validate_beacon(&encoded, Some("alpha-remote")).is_none());
        let mut wrong_type = remote.clone();
        wrong_type["type"] = json!("unrelated-packet");
        assert!(validate_beacon(
            &serde_json::to_vec(&wrong_type).unwrap(),
            Some("phoenix-local")
        )
        .is_none());
    }

    #[test]
    fn mdns_cards_use_the_shared_alpha_card_validator() {
        let valid = json!({
            "protocol": "alpha-a2a",
            "protocol_version": "1.0",
            "agent_id": "alpha-mdns-peer",
            "name": "Alpha mDNS Peer",
            "url": "http://192.168.1.42:8080",
            "websocket_url": "ws://192.168.1.42:8080/api/peer-network/ws",
            "version": "1.0.0",
            "capabilities": [],
            "supports": ["http", "websocket", "mdns-discovery"],
            "pairing_required": true,
            "credential": "must-not-survive-sanitization"
        });
        let card = sanitize_card(&valid, Some("phoenix-local"), "mdns").unwrap();
        assert_eq!(card["source"], "mdns");
        assert!(card.get("credential").is_none());
        assert!(sanitize_card(&valid, Some("alpha-mdns-peer"), "mdns").is_none());

        let mut wrong_protocol = valid;
        wrong_protocol["protocol"] = json!("unrelated");
        assert!(sanitize_card(&wrong_protocol, Some("phoenix-local"), "mdns").is_none());
    }
}
