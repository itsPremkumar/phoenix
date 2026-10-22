//! Reading a page with a real browser.
//!
//! Many pages are now a shell: the server sends a document with almost no text and a
//! script that fetches the rest. A reader service will render it, but a reader service
//! is somebody else's computer, and a research tool that reads every page through a
//! third party is a research tool that cannot read a private page and cannot be sure
//! what it read.
//!
//! This module drives a browser that is already on the machine — Chrome or Edge, both of
//! which are installed on most machines — over the DevTools protocol. The browser
//! renders the page and the text is read out of it. Nothing leaves the machine.
//!
//! The protocol is spoken over a websocket, so the only dependency is a websocket
//! client. The browser is launched in headless mode with a throwaway profile, and it is
//! killed when the read is done.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::extract;
use crate::fetch::{FetchedPage, ReadMethod};
use crate::http::WebClient;

/// How long the browser may take to start.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the page may take to load.
const PAGE_TIMEOUT: Duration = Duration::from_secs(25);

/// A browser that is already installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserBinary {
    /// The path of the executable.
    pub path: PathBuf,
    /// The name of the browser.
    pub name: &'static str,
}

/// Find a browser on this machine.
///
/// Chrome is preferred because it is the browser the web is tested against, and Edge is
/// the fallback because it is installed on every machine that runs a current Windows.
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

/// A running browser, kept alive for the length of one read.
struct Browser {
    child: Child,
    profile: PathBuf,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

/// Launch a headless browser with a debugging port.
async fn launch(binary: &BrowserBinary, port: u16) -> Result<Browser, String> {
    let profile = std::env::temp_dir().join(format!("phoenix-browser-{}", std::process::id()));
    std::fs::create_dir_all(&profile).map_err(|error| error.to_string())?;
    let child = Command::new(&binary.path)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-sandbox")
        .arg("--disable-dev-shm-usage")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--remote-allow-origins=*")
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("the browser could not be started: {error}"))?;
    Ok(Browser {
        child,
        profile,
    })
}

/// Wait for the browser to publish its debugging endpoint.
async fn wait_for_target(client: &WebClient, port: u16) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + LAUNCH_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if let Ok(response) = client
            .get(&format!("http://127.0.0.1:{port}/json/list"))
            .await
        {
            if let Ok(value) = serde_json::from_str::<Value>(&response.text()) {
                if let Some(target) = value.as_array().and_then(|targets| {
                    targets
                        .iter()
                        .find(|target| target.get("type").and_then(Value::as_str) == Some("page"))
                }) {
                    if let Some(websocket) = target
                        .get("webSocketDebuggerUrl")
                        .and_then(Value::as_str)
                    {
                        if !websocket.is_empty() {
                            return Ok(websocket.to_string());
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("the browser did not publish a debugging target in time".into())
}

/// A DevTools protocol connection.
struct Cdp {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
}

impl Cdp {
    /// Open a connection to a target.
    async fn connect(url: &str) -> Result<Self, String> {
        let (socket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| format!("the debugging socket could not be opened: {error}"))?;
        Ok(Self {
            socket,
            next_id: 0,
        })
    }

    /// Send a command and wait for its answer.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let message = json!({ "id": id, "method": method, "params": params });
        let text = message.to_string();
        self.socket
            .send(Message::Text(text.into()))
            .await
            .map_err(|error| format!("the command could not be sent: {error}"))?;
        let deadline = tokio::time::Instant::now() + PAGE_TIMEOUT;
        while tokio::time::Instant::now() < deadline {
            let Some(message) = self.socket.next().await else {
                return Err("the debugging socket closed".into());
            };
            let Ok(message) = message else {
                continue;
            };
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
        Err("the browser did not answer in time".into())
    }
}

/// Render a page and read its text.
///
/// The result is `None` when the browser is not installed, so a caller that does not
/// need rendering pays nothing for it.
pub async fn render(
    client: &WebClient,
    url: &str,
    _options: &crate::fetch::FetchOptions,
) -> Result<Option<FetchedPage>, String> {
    let Some(binary) = find_browser() else {
        return Ok(None);
    };
    let port = free_port().ok_or("no free port was found for the browser")?;
    let browser = launch(&binary, port).await?;
    let target = wait_for_target(client, port).await?;
    let mut cdp = Cdp::connect(&target).await?;
    cdp.call("Page.enable", json!({})).await?;
    cdp.call("Runtime.enable", json!({})).await?;
    cdp.call("Page.navigate", json!({ "url": url }))
        .await
        .map_err(|error| format!("the page could not be opened: {error}"))?;
    // Give the page time to settle. A page that has already loaded answers
    // immediately, so a short wait is enough for the common case.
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

/// Find a free TCP port.
fn free_port() -> Option<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    drop(listener);
    Some(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_found() {
        assert!(free_port().is_some());
    }

    #[test]
    fn the_browser_search_does_not_panic() {
        let _ = find_browser();
    }
}
