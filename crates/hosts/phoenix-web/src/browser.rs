use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::extract;
use crate::fetch::{FetchedPage, ReadMethod};
use crate::http::WebClient;

const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);

const PAGE_TIMEOUT: Duration = Duration::from_secs(25);

const TARGET_REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

const MAX_TARGET_LIST_BYTES: usize = 1024 * 1024;

const MAX_PROFILE_ALLOCATION_ATTEMPTS: usize = 128;

static NEXT_PROFILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserBinary {
    pub path: PathBuf,
    pub name: &'static str,
}

pub fn find_browser() -> Option<BrowserBinary> {
    let program_files = std::env::var("ProgramFiles").unwrap_or_default();
    let program_files_x86 = std::env::var("ProgramFiles(x86)").unwrap_or_default();
    let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut candidates: Vec<(PathBuf, &'static str)> = Vec::new();
    for root in [&program_files, &program_files_x86] {
        if root.is_empty() {
            continue;
        }
        candidates.push((
            PathBuf::from(root).join("Google/Chrome/Application/chrome.exe"),
            "chrome",
        ));
        candidates.push((
            PathBuf::from(root).join("Microsoft/Edge/Application/msedge.exe"),
            "edge",
        ));
    }
    if !local_app_data.is_empty() {
        candidates.push((
            PathBuf::from(&local_app_data).join("Google/Chrome/Application/chrome.exe"),
            "chrome",
        ));
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates.push((
            PathBuf::from(&home).join(".cache/ms-playwright/chromium_headless_shell"),
            "chromium",
        ));
    }
    candidates
        .into_iter()
        .find(|(path, _)| path.exists())
        .map(|(path, name)| BrowserBinary { path, name })
}

struct Browser {
    child: Child,
    profile: BrowserProfile,
}

impl Drop for Browser {
    fn drop(&mut self) {
        match self.child.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) => {
                if let Err(error) = self.child.kill() {
                    tracing::warn!(%error, "the headless browser process could not be stopped");
                }
            }
            Err(error) => {
                tracing::warn!(%error, "the headless browser process could not be checked");
            }
        }
        if let Err(error) = self.child.wait() {
            tracing::warn!(%error, "the headless browser process could not be reaped");
        }
    }
}

struct BrowserProfile {
    path: PathBuf,
}

impl BrowserProfile {
    fn create() -> Result<Self, String> {
        for _ in 0..MAX_PROFILE_ALLOCATION_ATTEMPTS {
            let id = NEXT_PROFILE_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("phoenix-browser-{}-{id}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "the browser profile directory could not be created: {error}"
                    ));
                }
            }
        }
        Err("a unique browser profile directory could not be allocated".into())
    }
}

impl Drop for BrowserProfile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    path = %self.path.display(),
                    %error,
                    "the temporary browser profile could not be removed"
                );
            }
        }
    }
}

async fn launch(binary: &BrowserBinary) -> Result<Browser, String> {
    let profile = BrowserProfile::create()?;
    let child = Command::new(&binary.path)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-sandbox")
        .arg("--disable-dev-shm-usage")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--remote-allow-origins=*")
        .arg("--remote-debugging-port=0")
        .arg(format!("--user-data-dir={}", profile.path.display()))
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("the browser could not be started: {error}"))?;
    Ok(Browser { child, profile })
}

fn parse_debugging_port(contents: &str) -> Option<u16> {
    contents
        .lines()
        .next()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
}

async fn wait_for_debugging_port(browser: &mut Browser) -> Result<u16, String> {
    let port_file = browser.profile.path.join("DevToolsActivePort");
    let deadline = tokio::time::Instant::now() + LAUNCH_TIMEOUT;
    loop {
        match tokio::fs::read_to_string(&port_file).await {
            Ok(contents) => {
                if let Some(port) = parse_debugging_port(&contents) {
                    return Ok(port);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "the browser debugging port could not be read: {error}"
                ));
            }
        }

        if let Some(status) = browser
            .child
            .try_wait()
            .map_err(|error| format!("the browser process could not be checked: {error}"))?
        {
            return Err(format!(
                "the browser exited before publishing a debugging port: {status}"
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("the browser did not publish a debugging port in time".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn wait_for_target(client: &WebClient, port: u16) -> Result<String, String> {
    let endpoint = format!("http://127.0.0.1:{port}/json/list");
    let deadline = tokio::time::Instant::now() + LAUNCH_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if let Ok(response) = client
            .raw()
            .get(&endpoint)
            .timeout(TARGET_REQUEST_TIMEOUT)
            .send()
            .await
        {
            if response.status().is_success() {
                let value = read_target_list(response).await?;
                if let Some(target) = value.as_array().and_then(|targets| {
                    targets
                        .iter()
                        .find(|target| target.get("type").and_then(Value::as_str) == Some("page"))
                }) {
                    if let Some(websocket) = target
                        .get("webSocketDebuggerUrl")
                        .and_then(Value::as_str)
                        .filter(|websocket| !websocket.is_empty())
                    {
                        return Ok(websocket.to_string());
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("the browser did not publish a debugging target in time".into())
}

async fn read_target_list(mut response: reqwest::Response) -> Result<Value, String> {
    let maximum = u64::try_from(MAX_TARGET_LIST_BYTES)
        .map_err(|error| format!("the target-list size limit is invalid: {error}"))?;
    if response
        .content_length()
        .is_some_and(|length| length > maximum)
    {
        return Err("the local browser returned an oversized target list".into());
    }

    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("the local browser target list could not be read: {error}"))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_TARGET_LIST_BYTES {
            return Err("the local browser returned an oversized target list".into());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body)
        .map_err(|error| format!("the local browser returned an invalid target list: {error}"))
}

fn validate_debug_endpoint(websocket: &str, expected_port: u16) -> Result<(), String> {
    let parsed = url::Url::parse(websocket)
        .map_err(|_| "the browser returned an invalid debugging endpoint".to_string())?;
    let loopback_host = parsed.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    });
    if parsed.scheme() != "ws"
        || parsed.port() != Some(expected_port)
        || !loopback_host
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("the browser returned a non-local debugging endpoint".into());
    }
    Ok(())
}

struct Cdp {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
}

impl Cdp {
    async fn connect(url: &str) -> Result<Self, String> {
        let (socket, _) =
            tokio::time::timeout(LAUNCH_TIMEOUT, tokio_tungstenite::connect_async(url))
                .await
                .map_err(|_| "the debugging socket connection timed out".to_string())?
                .map_err(|error| format!("the debugging socket could not be opened: {error}"))?;
        Ok(Self { socket, next_id: 0 })
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.call_with_timeout(method, params, PAGE_TIMEOUT).await
    }

    async fn call_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| "the browser command identifier space is exhausted".to_string())?;
        let id = self.next_id;
        let message = json!({ "id": id, "method": method, "params": params });
        let text = message.to_string();
        let deadline = tokio::time::Instant::now() + timeout;
        tokio::time::timeout_at(deadline, self.socket.send(Message::Text(text.into())))
            .await
            .map_err(|_| "sending the browser command timed out".to_string())?
            .map_err(|error| format!("the command could not be sent: {error}"))?;
        loop {
            let message = tokio::time::timeout_at(deadline, self.socket.next())
                .await
                .map_err(|_| "the browser did not answer in time".to_string())?
                .ok_or_else(|| "the debugging socket closed".to_string())?
                .map_err(|error| format!("the debugging socket failed: {error}"))?;
            let Message::Text(text) = message else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if value.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = value.get("error") {
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("the browser refused the command");
                    return Err(message.to_string());
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }
}

pub async fn render(
    client: &WebClient,
    url: &str,
    _options: &crate::fetch::FetchOptions,
) -> Result<Option<FetchedPage>, String> {
    let Some(binary) = find_browser() else {
        return Ok(None);
    };
    let mut browser = launch(&binary).await?;
    let port = wait_for_debugging_port(&mut browser).await?;
    let target = wait_for_target(client, port).await?;
    validate_debug_endpoint(&target, port)?;
    let mut cdp = Cdp::connect(&target).await?;
    cdp.call("Page.enable", json!({})).await?;
    cdp.call("Runtime.enable", json!({})).await?;
    cdp.call("Page.navigate", json!({ "url": url }))
        .await
        .map_err(|error| format!("the page could not be opened: {error}"))?;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let evaluated = cdp
        .call(
            "Runtime.evaluate",
            json!({
                "expression": "({title: document.title, text: document.body ? document.body.innerText : '', html: document.documentElement ? document.documentElement.outerHTML : ''})",
                "returnByValue": true
            }),
        )
        .await?;
    let value = evaluated
        .get("result")
        .and_then(|result| result.get("value"))
        .cloned()
        .unwrap_or(Value::Null);
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let page_html = value
        .get("html")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let readable = extract::readable(&page_html);
    let text = if text.trim().is_empty() {
        readable.text.clone()
    } else {
        text
    };
    drop(cdp);
    drop(browser);
    Ok(Some(FetchedPage {
        requested_url: url.to_string(),
        final_url: url.to_string(),
        status: 200,
        content_type: "text/html".into(),
        title: if title.is_empty() {
            readable.title.clone()
        } else {
            title
        },
        text,
        markdown: readable.markdown.clone(),
        excerpt: readable.excerpt.clone(),
        meta: readable.meta.clone(),
        method: ReadMethod::Browser,
        tables: extract::extract_tables(&page_html),
        structured_data: extract::extract_json_ld(&page_html),
        links: extract::extract_links(&page_html, url),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn debugging_port_is_read_from_the_first_active_port_line() {
        assert_eq!(
            parse_debugging_port("43123\n/devtools/browser/id\n"),
            Some(43123)
        );
        for contents in ["", "0\n/devtools/browser/id\n", "not-a-port", "65536"] {
            assert_eq!(parse_debugging_port(contents), None);
        }
    }

    #[test]
    fn the_browser_search_does_not_panic() {
        let _ = find_browser();
    }

    #[test]
    fn browser_profile_directories_are_unique_and_removed_on_drop() -> Result<(), String> {
        let first = BrowserProfile::create()?;
        let second = BrowserProfile::create()?;
        let first_path = first.path.clone();
        let second_path = second.path.clone();

        if first_path == second_path {
            return Err("concurrent browser runs received the same profile directory".into());
        }
        if !first_path.is_dir() || !second_path.is_dir() {
            return Err("a created browser profile directory is missing".into());
        }

        drop(first);
        if first_path.exists() {
            return Err("the browser profile directory was not removed on drop".into());
        }
        Ok(())
    }

    #[test]
    fn a_debugging_endpoint_must_stay_on_the_local_browser_port() -> Result<(), String> {
        validate_debug_endpoint("ws://127.0.0.1:43123/devtools/page/1", 43123)?;
        validate_debug_endpoint("ws://localhost:43123/devtools/page/1", 43123)?;
        for endpoint in [
            "ws://example.com:43123/devtools/page/1",
            "ws://127.0.0.1:43124/devtools/page/1",
            "wss://127.0.0.1:43123/devtools/page/1",
            "ws://user:password@127.0.0.1:43123/devtools/page/1",
        ] {
            if validate_debug_endpoint(endpoint, 43123).is_ok() {
                return Err(format!("the non-local endpoint was accepted: {endpoint}"));
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn target_discovery_can_reach_chromium_on_loopback() -> Result<(), String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("the local test server could not bind: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("the local test server has no address: {error}"))?
            .port();
        let expected = format!("ws://127.0.0.1:{port}/devtools/page/1");
        let expected_for_server = expected.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener
                .accept()
                .await
                .map_err(|error| format!("the local test request failed: {error}"))?;
            let mut request = [0_u8; 2048];
            let read = stream
                .read(&mut request)
                .await
                .map_err(|error| format!("the local test request could not be read: {error}"))?;
            if read == 0 {
                return Err("the local test request was empty".into());
            }
            let body = serde_json::json!([{
                "type": "page",
                "webSocketDebuggerUrl": expected_for_server
            }])
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(response.as_bytes())
                .await
                .map_err(|error| format!("the local test response could not be written: {error}"))
        });

        let web = crate::LiveWeb::new(crate::WebOptions::default())
            .map_err(|error| format!("the web client could not be built: {error}"))?;
        let target = wait_for_target(web.client(), port).await?;
        server
            .await
            .map_err(|error| format!("the local test task failed: {error}"))??;
        if target != expected {
            return Err(format!("unexpected browser debugging target: {target}"));
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_silent_debugging_socket_returns_at_the_command_deadline() -> Result<(), String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| format!("the local test server could not bind: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("the local test server has no address: {error}"))?
            .port();
        let server = tokio::spawn(async move {
            let (stream, _) = listener
                .accept()
                .await
                .map_err(|error| format!("the local test request failed: {error}"))?;
            let _socket = tokio_tungstenite::accept_async(stream)
                .await
                .map_err(|error| format!("the local test websocket failed: {error}"))?;
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok::<(), String>(())
        });

        let mut cdp = Cdp::connect(&format!("ws://127.0.0.1:{port}/devtools/page/1")).await?;
        let result = cdp
            .call_with_timeout("Runtime.enable", json!({}), Duration::from_millis(20))
            .await;
        drop(cdp);
        server
            .await
            .map_err(|error| format!("the local test task failed: {error}"))??;
        if !matches!(result, Err(error) if error == "the browser did not answer in time") {
            return Err("a silent debugging socket did not respect its deadline".into());
        }
        Ok(())
    }
}
