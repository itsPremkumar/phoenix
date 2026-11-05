//! A full browser session over a persistent browser-level CDP WebSocket.
//!
//! The [`Browser`](crate::Browser) client talks to individual pages through the
//! HTTP discovery endpoints — that works on Chromium, but Obscura serves only
//! the browser-level WebSocket (`ws://127.0.0.1:{port}/devtools/browser`). A
//! [`BrowserSession`] connects once to that browser endpoint and drives pages
//! through `Target.createTarget` / `Target.attachToTarget` / `sessionId`-scoped
//! commands, which works identically on Chromium and Obscura.
//!
//! [`BrowserSession::launch`] is the one-call setup: resolve the engine
//! (downloading Obscura on first use), start the process, wait for readiness,
//! and hand back a session ready to drive pages.

use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::engine::{launch, CdpDiscovery, Engine, LaunchSpec};
use crate::{BrowserConfig, BrowserError, PageInfo, MAX_SCREENSHOT_BYTES};

type WsStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// One attached page: its target, its CDP session, and its current URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageHandle {
    /// The DevTools target id.
    pub target_id: String,
    /// The flat session id from `Target.attachToTarget`.
    pub session_id: String,
    /// The URL the page had when the handle was created or last navigated.
    pub url: String,
}

/// A launched-or-connected browser driven over one persistent CDP connection.
pub struct BrowserSession {
    pub engine: Engine,
    config: BrowserConfig,
    socket: Mutex<WsStream>,
    next_id: AtomicU64,
    /// `Some` when we started the process ourselves; killed on drop.
    _launched: Option<crate::engine::LaunchedEngine>,
}

impl BrowserSession {
    /// Full setup: resolve the engine (downloading it when missing), start it,
    /// wait for readiness, and connect. A configured `remote_endpoint`
    /// short-circuits the local launch entirely.
    pub async fn launch(config: BrowserConfig) -> Result<Self, BrowserError> {
        let spec = LaunchSpec {
            engine: config.engine,
            obscura_version: config.obscura_version.clone(),
            obscura_variant: config.obscura_variant,
            headless_shell_version: config.headless_shell_version.clone(),
            lightpanda_version: config.lightpanda_version.clone(),
            remote_endpoint: config.remote_endpoint.clone(),
            install_dir: config.install_dir.clone(),
            allow_download: config.allow_download,
            allow_private_network: false,
        };
        let launched = launch(&spec, config.debug_port, config.headless).await?;
        let ws_url = match &launched.discovery {
            CdpDiscovery::WebSocket { url } => url.clone(),
            CdpDiscovery::Http { port } => {
                http_websocket_url(*port, config.command_timeout_ms).await?
            }
            CdpDiscovery::Remote { url } => url.clone(),
        };
        Self::connect(config, ws_url, launched.engine)
            .await
            .map(|session| Self {
                _launched: Some(launched),
                ..session
            })
    }

    /// Attach to an already-running engine's browser WebSocket.
    pub async fn connect(
        config: BrowserConfig,
        ws_url: impl Into<String>,
        engine: Engine,
    ) -> Result<Self, BrowserError> {
        let (socket, _) = tokio_tungstenite::connect_async(ws_url.into())
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;
        Ok(Self {
            engine,
            config,
            socket: Mutex::new(socket),
            next_id: AtomicU64::new(1),
            _launched: None,
        })
    }

    /// The configuration the session was built with.
    pub fn config(&self) -> &BrowserConfig {
        &self.config
    }

    /// Send one raw browser-level command without a session scope.
    pub async fn browser_command(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, BrowserError> {
        self.send(None, method, params).await
    }

    /// Send one `sessionId`-scoped command and await its result.
    pub async fn command(
        &self,
        page: &PageHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, BrowserError> {
        self.send(Some(&page.session_id), method, params).await
    }

    async fn send(
        &self,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, BrowserError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut command = json!({"id": id, "method": method, "params": params});
        if let Some(session_id) = session_id {
            command["sessionId"] = json!(session_id);
        }
        let mut socket = self.socket.lock().await;
        socket
            .send(Message::Text(command.to_string().into()))
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;
        let deadline =
            tokio::time::Duration::from_millis(self.config.command_timeout_ms.max(1_000));
        let result = tokio::time::timeout(deadline, async {
            while let Some(message) = socket.next().await {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => return Err(BrowserError::Unreachable(error.to_string())),
                };
                let text = match message {
                    Message::Text(text) => text.to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(payload) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                if payload.get("id").and_then(Value::as_u64) != Some(id) {
                    continue; // events and other in-flight answers
                }
                if let Some(error) = payload.get("error") {
                    return Err(BrowserError::Protocol(error.to_string()));
                }
                return Ok(payload.get("result").cloned().unwrap_or(Value::Null));
            }
            Err(BrowserError::Unreachable("the socket closed".into()))
        })
        .await
        .map_err(|_| BrowserError::Timeout)?;
        result
    }

    /// All open pages, via `Target.getTargets` (works on both engines).
    pub async fn pages(&self) -> Result<Vec<PageInfo>, BrowserError> {
        let result = self.browser_command("Target.getTargets", json!({})).await?;
        Ok(result
            .get("targetInfos")
            .and_then(Value::as_array)
            .map(|targets| {
                targets
                    .iter()
                    .filter(|target| target.get("type").and_then(Value::as_str) == Some("page"))
                    .map(|target| PageInfo {
                        target_id: target
                            .get("targetId")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        url: target
                            .get("url")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        title: target
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Open a new page and attach to it.
    pub async fn new_page(&self, url: &str) -> Result<PageHandle, BrowserError> {
        self.config.check_url(url)?;
        let result = self
            .browser_command("Target.createTarget", json!({"url": url}))
            .await?;
        let target_id = result
            .get("targetId")
            .and_then(Value::as_str)
            .ok_or_else(|| BrowserError::Protocol("createTarget returned no targetId".into()))?
            .to_string();
        self.attach(&target_id).await
    }

    /// Attach a flat session to an existing target.
    pub async fn attach(&self, target_id: &str) -> Result<PageHandle, BrowserError> {
        let result = self
            .browser_command(
                "Target.attachToTarget",
                json!({"targetId": target_id, "flatten": true}),
            )
            .await?;
        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| BrowserError::Protocol("attachToTarget returned no sessionId".into()))?
            .to_string();
        let url = self
            .pages()
            .await
            .ok()
            .and_then(|pages| {
                pages
                    .into_iter()
                    .find(|page| page.target_id == target_id)
                    .map(|page| page.url)
            })
            .unwrap_or_default();
        Ok(PageHandle {
            target_id: target_id.to_owned(),
            session_id,
            url,
        })
    }

    /// Close a page.
    pub async fn close_page(&self, page: &PageHandle) -> Result<(), BrowserError> {
        self.browser_command("Target.closeTarget", json!({"targetId": page.target_id}))
            .await?;
        Ok(())
    }

    // -- High-level page operations (mirrors of Browser) ---------------------

    /// Navigate and return where the page ended up.
    pub async fn navigate(&self, page: &mut PageHandle, url: &str) -> Result<String, BrowserError> {
        self.config.check_url(url)?;
        self.command(page, "Page.navigate", json!({"url": url}))
            .await?;
        page.url = url.to_owned();
        Ok(url.to_owned())
    }

    /// The visible text of the page.
    pub async fn content(&self, page: &PageHandle) -> Result<String, BrowserError> {
        let result = self
            .command(
                page,
                "Runtime.evaluate",
                json!({
                    "expression": "document.body ? document.body.innerText : ''",
                    "returnByValue": true,
                }),
            )
            .await?;
        Ok(extract_value_string(&result))
    }

    /// Run JavaScript in the page and return its value.
    pub async fn evaluate(
        &self,
        page: &PageHandle,
        expression: &str,
    ) -> Result<Value, BrowserError> {
        let result = self
            .command(
                page,
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;
        Ok(result.get("result").cloned().unwrap_or(Value::Null))
    }

    /// A screenshot of the page, as a PNG.
    pub async fn screenshot(&self, page: &PageHandle) -> Result<Vec<u8>, BrowserError> {
        let result = self
            .command(page, "Page.captureScreenshot", json!({"format": "png"}))
            .await?;
        let encoded = result
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| BrowserError::Protocol("the screenshot carries no data".into()))?;
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| BrowserError::Protocol(error.to_string()))?;
        if bytes.len() > MAX_SCREENSHOT_BYTES {
            return Err(BrowserError::TooLarge);
        }
        Ok(bytes)
    }

    /// Click an element, by a CSS selector.
    pub async fn click(&self, page: &PageHandle, selector: &str) -> Result<bool, BrowserError> {
        let expression = format!(
            "(() => {{ const element = document.querySelector({}); if (!element) return false; \
             element.click(); return true; }})()",
            serde_json::to_string(selector).unwrap_or_default()
        );
        let result = self.evaluate(page, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// Type into an element, by a CSS selector.
    pub async fn type_text(
        &self,
        page: &PageHandle,
        selector: &str,
        text: &str,
    ) -> Result<bool, BrowserError> {
        let expression = format!(
            "(() => {{ const element = document.querySelector({}); if (!element) return false; \
             element.focus(); element.value = {}; element.dispatchEvent(new Event('input', \
             {{bubbles: true}})); return true; }})()",
            serde_json::to_string(selector).unwrap_or_default(),
            serde_json::to_string(text).unwrap_or_default()
        );
        let result = self.evaluate(page, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// Find the elements that match a selector, and report their text.
    pub async fn find(
        &self,
        page: &PageHandle,
        selector: &str,
    ) -> Result<Vec<String>, BrowserError> {
        let expression = format!(
            "Array.from(document.querySelectorAll({})).map(element => \
             (element.innerText || element.textContent || '').trim()).filter(Boolean)",
            serde_json::to_string(selector).unwrap_or_default()
        );
        let result = self.evaluate(page, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|value| value.to_string())
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Wait for a selector to appear, up to a number of milliseconds.
    pub async fn wait_for(
        &self,
        page: &PageHandle,
        selector: &str,
        timeout_ms: u64,
    ) -> Result<bool, BrowserError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        while std::time::Instant::now() < deadline {
            let expression = format!(
                "!!document.querySelector({})",
                serde_json::to_string(selector).unwrap_or_default()
            );
            let result = self.evaluate(page, &expression).await?;
            if result
                .get("value")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Ok(true);
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        Ok(false)
    }

    /// Close the session socket. The engine process, when we launched it, is
    /// killed when this session is dropped.
    pub async fn shutdown(&self) {
        let mut socket = self.socket.lock().await;
        let _ = socket.close(None).await;
    }
}

fn extract_value_string(result: &Value) -> String {
    result
        .get("result")
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Resolve Chromium's browser WebSocket from the HTTP discovery endpoint.
async fn http_websocket_url(port: u16, timeout_ms: u64) -> Result<String, BrowserError> {
    let url = format!("http://127.0.0.1:{port}/json/version");
    let response = reqwest::Client::new()
        .get(&url)
        .timeout(std::time::Duration::from_millis(timeout_ms.max(1_000)))
        .send()
        .await
        .map_err(|error| BrowserError::Unreachable(error.to_string()))?;
    let payload: Value = response
        .json()
        .await
        .map_err(|error| BrowserError::Protocol(error.to_string()))?;
    payload
        .get("webSocketDebuggerUrl")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            BrowserError::Protocol("/json/version carried no webSocketDebuggerUrl".into())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_handles_carry_target_and_session() {
        let handle = PageHandle {
            target_id: "T1".into(),
            session_id: "S1".into(),
            url: "about:blank".into(),
        };
        assert_eq!(handle.target_id, "T1");
    }

    #[test]
    fn value_extraction_handles_missing_fields() {
        assert_eq!(
            extract_value_string(&json!({"result": {"value": "x"}})),
            "x"
        );
        assert_eq!(extract_value_string(&json!({})), "");
    }
}
