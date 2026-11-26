use std::sync::Arc;

use futures::io::{AsyncRead, AsyncWrite};
use iroh::{
    endpoint::Connection,
    protocol::{AcceptError, ProtocolHandler, Router},
    Endpoint, EndpointId,
};
use tokio::sync::Mutex;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use crate::roaming::card::ConnectionCard;
use crate::roaming::directory::{Direction, Directory};
use crate::roaming::error::RoamingError;
use crate::roaming::frame::{read_frame, write_frame};
use crate::roaming::handshake::{ClientHello, HostAck};
use crate::roaming::identity::RoamingIdentity;
use crate::roaming::relay::RelaySettings;
use crate::roaming::trust::TrustBook;

pub const ROAMING_ACP_ALPN: &[u8] = b"phoenix-acp/1";

const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const DEFAULT_REVOCATION_POLL: std::time::Duration = std::time::Duration::from_secs(2);

pub trait AcpStreamServer: Send + Sync + 'static {
    fn serve_stream(
        &self,
        client: EndpointId,
        recv: Box<dyn AsyncRead + Send + Unpin>,
        send: Box<dyn AsyncWrite + Send + Unpin>,
    ) -> futures::future::BoxFuture<'static, anyhow::Result<()>>;

    fn agent_id(&self) -> String;
}

pub struct RoamingConfig {
    pub identity: RoamingIdentity,
    pub relay: RelaySettings,
    pub trust: TrustBook,
    pub trust_path: Option<std::path::PathBuf>,
    pub directory: Directory,
    pub bind_addr: Option<std::net::SocketAddr>,
    pub relay_tls: Option<iroh::tls::CaTlsConfig>,
}

impl RoamingConfig {
    pub fn new(identity: RoamingIdentity) -> Self {
        Self {
            identity,
            relay: RelaySettings::N0Default,
            trust: TrustBook::new(),
            trust_path: None,
            directory: Directory::new(),
            bind_addr: None,
            relay_tls: None,
        }
    }

    pub fn with_relay(mut self, relay: RelaySettings) -> Self {
        self.relay = relay;
        self
    }

    pub fn with_bind_addr(mut self, addr: std::net::SocketAddr) -> Self {
        self.bind_addr = Some(addr);
        self
    }
}

pub struct RoamingNode {
    endpoint: Endpoint,
    router: Mutex<Option<Router>>,
    trust: Arc<Mutex<TrustBook>>,
    trust_path: Option<std::path::PathBuf>,
    directory: Directory,
    relay: RelaySettings,
    live: Mutex<std::collections::HashMap<EndpointId, Vec<Connection>>>,
    revocation_watcher: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl RoamingNode {
    pub async fn bind(config: RoamingConfig) -> Result<Arc<Self>, RoamingError> {
        let relay_mode = config.relay.to_relay_mode()?;
        let relay = config.relay.clone();
        let relays_disabled = matches!(config.relay, RelaySettings::Disabled);
        let mut builder = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(config.identity.secret_key().clone())
            .relay_mode(relay_mode);
        if let Some(addr) = config.bind_addr {
            if relays_disabled && addr.is_ipv4() {
                builder = builder.clear_ip_transports();
            }
            builder = builder
                .bind_addr(addr)
                .map_err(|e| RoamingError::Transport(format!("invalid bind address: {e}")))?;
        }
        if let Some(relay_tls) = config.relay_tls {
            builder = builder.ca_tls_config(relay_tls);
        }
        let endpoint = builder
            .bind()
            .await
            .map_err(|e| RoamingError::Transport(format!("failed to bind endpoint: {e}")))?;

        Ok(Arc::new(Self {
            endpoint,
            router: Mutex::new(None),
            trust: Arc::new(Mutex::new(config.trust)),
            trust_path: config.trust_path,
            directory: config.directory,
            relay,
            live: Mutex::new(std::collections::HashMap::new()),
            revocation_watcher: Mutex::new(None),
        }))
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn trust(&self) -> Arc<Mutex<TrustBook>> {
        self.trust.clone()
    }

    pub async fn share(
        self: &Arc<Self>,
        server: Arc<dyn AcpStreamServer>,
    ) -> Result<(), RoamingError> {
        let handler = RoamingAcpHandler {
            node: self.clone(),
            server,
        };
        let router = Router::builder(self.endpoint.clone())
            .accept(ROAMING_ACP_ALPN, handler)
            .spawn();
        *self.router.lock().await = Some(router);
        self.watch_revocations(DEFAULT_REVOCATION_POLL).await;
        Ok(())
    }

    pub async fn wait_online(&self, timeout: std::time::Duration) -> bool {
        tokio::time::timeout(timeout, self.endpoint.online())
            .await
            .is_ok()
    }

    pub fn live_relay_urls(&self) -> Vec<String> {
        self.endpoint
            .addr()
            .addrs
            .into_iter()
            .filter_map(|addr| match addr {
                iroh::TransportAddr::Relay(url) => Some(url.to_string()),
                _ => None,
            })
            .collect()
    }

    pub fn card(&self) -> ConnectionCard {
        let mut relay_urls = self.relay.advertised_urls();
        for url in self.live_relay_urls() {
            if !relay_urls.contains(&url) {
                relay_urls.push(url);
            }
        }
        ConnectionCard::new(self.endpoint_id(), relay_urls)
    }

    pub async fn shutdown(&self) -> Result<(), RoamingError> {
        if let Some(watcher) = self.revocation_watcher.lock().await.take() {
            watcher.abort();
        }
        if let Some(router) = self.router.lock().await.take() {
            router
                .shutdown()
                .await
                .map_err(|e| RoamingError::Transport(format!("router shutdown: {e}")))?;
        }
        self.endpoint.close().await;
        Ok(())
    }

    async fn register_live(&self, client: EndpointId, connection: Connection) {
        self.live
            .lock()
            .await
            .entry(client)
            .or_default()
            .push(connection);
    }

    async fn unregister_live(&self, client: EndpointId, connection: &Connection) {
        let mut live = self.live.lock().await;
        if let Some(conns) = live.get_mut(&client) {
            conns.retain(|c| c.stable_id() != connection.stable_id());
            if conns.is_empty() {
                live.remove(&client);
            }
        }
    }

    pub async fn enforce_trust(&self, trust: &TrustBook) -> usize {
        let to_close: Vec<(EndpointId, Vec<Connection>)> = {
            let mut live = self.live.lock().await;
            let revoked: Vec<EndpointId> = live
                .keys()
                .filter(|key| !trust.is_allowed(key))
                .copied()
                .collect();
            revoked
                .into_iter()
                .filter_map(|key| live.remove(&key).map(|conns| (key, conns)))
                .collect()
        };
        let mut closed = 0;
        for (client, conns) in to_close {
            for conn in conns {
                conn.close(0u32.into(), b"revoked");
                closed += 1;
                self.directory.record_disconnect(client, now_ms()).await;
            }
            tracing::info!(%client, "roaming: force-closed live connection(s) for revoked key");
        }
        closed
    }

    pub async fn watch_revocations(self: &Arc<Self>, poll: std::time::Duration) {
        let Some(path) = self.trust_path.clone() else {
            return;
        };
        let node = Arc::downgrade(self);
        let handle = tokio::spawn(async move {
            let mut last_modified: Option<std::time::SystemTime> = None;
            loop {
                tokio::time::sleep(poll).await;
                let Some(node) = node.upgrade() else { break };
                let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                if modified == last_modified {
                    continue;
                }
                match TrustBook::load(&path) {
                    Ok(book) => {
                        last_modified = modified;
                        node.enforce_trust(&book).await;
                    }
                    Err(e) => {
                        tracing::warn!("roaming: trust reload failed in revocation watcher: {e}");
                    }
                }
            }
        });
        if let Some(old) = self.revocation_watcher.lock().await.replace(handle) {
            old.abort();
        }
    }

    pub async fn connect(
        &self,
        card: &ConnectionCard,
        label: Option<String>,
    ) -> Result<RoamingClientStream, RoamingError> {
        let addr = card.endpoint_addr()?;
        self.connect_with_addr(addr, label).await
    }

    pub async fn connect_with_addr(
        &self,
        addr: iroh::EndpointAddr,
        label: Option<String>,
    ) -> Result<RoamingClientStream, RoamingError> {
        let conn = self
            .endpoint
            .connect(addr, ROAMING_ACP_ALPN)
            .await
            .map_err(|e| RoamingError::Transport(format!("connect failed: {e}")))?;

        let handshake = async {
            let (mut send, mut recv) = conn
                .open_bi()
                .await
                .map_err(|e| RoamingError::Transport(format!("open_bi failed: {e}")))?;

            let hello = ClientHello::new(label);
            let hello_bytes = serde_json::to_vec(&hello)
                .map_err(|e| RoamingError::Transport(format!("encode hello: {e}")))?;
            write_frame(&mut send, &hello_bytes).await?;

            let ack_bytes = read_frame(&mut recv).await?;
            let ack: HostAck = serde_json::from_slice(&ack_bytes)
                .map_err(|e| RoamingError::Transport(format!("decode ack: {e}")))?;
            Ok::<_, RoamingError>((send, recv, ack))
        };
        let (send, recv, ack) = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake)
            .await
            .map_err(|_| RoamingError::Transport("handshake timed out".into()))??;

        match ack {
            HostAck::Accepted { agent_id } => {
                let agent_id =
                    sanitize_label(agent_id).unwrap_or_else(|| "remote-agent".to_string());
                self.directory
                    .record_connect(
                        conn.remote_id(),
                        None,
                        Direction::Outbound,
                        Some(agent_id.clone()),
                        now_ms(),
                    )
                    .await;
                {
                    let directory = self.directory.clone();
                    let remote = conn.remote_id();
                    let watched = conn.clone();
                    tokio::spawn(async move {
                        watched.closed().await;
                        directory.record_disconnect(remote, now_ms()).await;
                    });
                }
                Ok(RoamingClientStream {
                    agent_id,
                    conn,
                    send,
                    recv,
                })
            }
            HostAck::Rejected { code } => Err(RoamingError::Rejected(code)),
        }
    }
}

pub struct RoamingClientStream {
    pub agent_id: String,
    pub conn: Connection,
    pub send: iroh::endpoint::SendStream,
    pub recv: iroh::endpoint::RecvStream,
}

impl RoamingClientStream {
    pub fn into_futures_io(
        self,
    ) -> (
        impl AsyncWrite + Send + Unpin,
        impl AsyncRead + Send + Unpin,
        Connection,
    ) {
        (self.send.compat_write(), self.recv.compat(), self.conn)
    }
}

struct RoamingAcpHandler {
    node: Arc<RoamingNode>,
    server: Arc<dyn AcpStreamServer>,
}

impl std::fmt::Debug for RoamingAcpHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RoamingAcpHandler")
    }
}

impl ProtocolHandler for RoamingAcpHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let client = connection.remote_id();

        let handshake = async {
            let (send, mut recv) = connection.accept_bi().await?;
            let decision = self.authorize(client, &mut recv).await;
            Ok::<_, AcceptError>((send, recv, decision))
        };
        let (mut send, recv, decision) =
            match tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake).await {
                Ok(Ok(parts)) => parts,
                Ok(Err(e)) => return Err(e),
                Err(_) => {
                    tracing::info!(%client, "roaming: handshake timed out; dropping connection");
                    return Ok(());
                }
            };
        match decision {
            Ok(label) => {
                let agent_id = self.server.agent_id();
                let ack = HostAck::Accepted {
                    agent_id: agent_id.clone(),
                };
                if let Err(e) = send_ack(&mut send, &ack).await {
                    tracing::warn!("roaming: failed to send accept ack: {e}");
                    return Ok(());
                }
                self.node.register_live(client, connection.clone()).await;

                let still_allowed = match &self.node.trust_path {
                    Some(path) => match TrustBook::load(path) {
                        Ok(book) => book.is_allowed(&client),
                        Err(e) => {
                            tracing::warn!(%client, "roaming: trust recheck failed, closing: {e}");
                            false
                        }
                    },
                    None => self.node.trust.lock().await.is_allowed(&client),
                };
                if !still_allowed {
                    self.node.unregister_live(client, &connection).await;
                    connection.close(0u32.into(), b"revoked");
                    tracing::info!(%client, "roaming: revoked during accept; closed connection");
                    return Ok(());
                }

                self.node
                    .directory
                    .record_connect(client, label, Direction::Inbound, Some(agent_id), now_ms())
                    .await;
                let recv_box: Box<dyn AsyncRead + Send + Unpin> = Box::new(recv.compat());
                let send_box: Box<dyn AsyncWrite + Send + Unpin> = Box::new(send.compat_write());
                if let Err(e) = self.server.serve_stream(client, recv_box, send_box).await {
                    tracing::warn!("roaming: ACP session ended with error: {e}");
                }
                self.node.unregister_live(client, &connection).await;
                self.node
                    .directory
                    .record_disconnect(client, now_ms())
                    .await;
            }
            Err(reason) => {
                let ack = HostAck::Rejected {
                    code: reason.to_string(),
                };
                let _ = send_ack(&mut send, &ack).await;
                let _ = send.finish();
                let _ =
                    tokio::time::timeout(std::time::Duration::from_secs(3), connection.closed())
                        .await;
                tracing::info!(%client, reason = %reason, "roaming: rejected connection");
            }
        }
        Ok(())
    }
}

impl RoamingAcpHandler {
    async fn authorize(
        &self,
        client: EndpointId,
        recv: &mut iroh::endpoint::RecvStream,
    ) -> Result<Option<String>, String> {
        let hello_bytes = read_frame(recv).await.map_err(|e| e.to_string())?;
        let hello: ClientHello =
            serde_json::from_slice(&hello_bytes).map_err(|e| format!("bad hello: {e}"))?;

        let refreshed = match &self.node.trust_path {
            Some(path) => match TrustBook::load(path) {
                Ok(book) => Some(book),
                Err(e) => {
                    tracing::warn!(%client, "roaming: trust reload failed, refusing: {e}");
                    return Err("unavailable".to_string());
                }
            },
            None => None,
        };
        let trust = match &refreshed {
            Some(book) => book,
            None => &*self.node.trust.lock().await,
        };
        if trust.is_key_revoked(&client) {
            return Err("revoked".to_string());
        }
        if !trust.is_allowed(&client) {
            return Err("not_allowlisted".to_string());
        }

        Ok(hello.label.and_then(sanitize_label))
    }
}

async fn send_ack(
    send: &mut iroh::endpoint::SendStream,
    ack: &HostAck,
) -> Result<(), RoamingError> {
    let bytes =
        serde_json::to_vec(ack).map_err(|e| RoamingError::Transport(format!("encode ack: {e}")))?;
    write_frame(send, &bytes).await
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sanitize_label(label: String) -> Option<String> {
    const MAX_LABEL_CHARS: usize = 64;
    let cleaned: String = label
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_label;

    #[test]
    fn sanitize_label_strips_control_chars_and_caps_length() {
        assert_eq!(sanitize_label("laptop".into()), Some("laptop".into()));
        assert_eq!(
            sanitize_label("lap\x1b[31mtop\n".into()),
            Some("lap[31mtop".into())
        );
        assert_eq!(sanitize_label("   ".into()), None);
        assert_eq!(sanitize_label("\n\t".into()), None);
        let long = "x".repeat(200);
        assert_eq!(sanitize_label(long).unwrap().chars().count(), 64);
    }
}
