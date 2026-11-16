use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::extract;
use crate::fetch::{FetchedPage, ReadMethod};
use crate::http::WebClient;

const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);

const PAGE_TIMEOUT: Duration = Duration::from_secs(25);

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
    profile: PathBuf,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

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
    Ok(Browser { child, profile })
}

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
                    if let Some(websocket) =
                        target.get("webSocketDebuggerUrl").and_then(Value::as_str)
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

struct Cdp {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
}

impl Cdp {
    async fn connect(url: &str) -> Result<Self, String> {
        let (socket, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| format!("the debugging socket could not be opened: {error}"))?;
        Ok(Self { socket, next_id: 0 })
    }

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
