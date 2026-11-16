use base64::Engine;
use chromiumoxide::browser::BrowserConfig;
use chromiumoxide::{Browser, Page};
use futures::StreamExt;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::shim::config::BrowserConfig as ConfigBrowserConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    Closed,
    NothingOpen,
    Failed,
}

#[derive(Clone)]
pub struct BrowserManager {
    inner: Arc<Mutex<ManagerInner>>,
    config: Arc<ConfigBrowserConfig>,
    pub(crate) events: super::events::EventLog,
}

struct ManagerInner {
    browser: Option<Browser>,
    pages: HashMap<String, Page>,
    handler_handle: Option<tokio::task::JoinHandle<()>>,
    headless: bool,
    last_screenshot_hash: HashMap<uuid::Uuid, u64>,
    consecutive_identical_screenshots: HashMap<uuid::Uuid, u32>,
}

impl Drop for ManagerInner {
    fn drop(&mut self) {
        if self.browser.is_none() && self.handler_handle.is_none() {
            return;
        }
        self.pages.clear();
        self.browser.take();
        if let Some(h) = self.handler_handle.take() {
            h.abort();
        }
        tracing::debug!("browser: ManagerInner dropped — handler aborted, CDP closed");
    }
}

pub(crate) fn normalize_cdp_endpoint(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    for (ws_scheme, http_scheme) in [("ws://", "http://"), ("wss://", "https://")] {
        if let Some(rest) = trimmed.strip_prefix(ws_scheme) {
            if !rest.contains('/') {
                return format!("{http_scheme}{rest}");
            }
            return endpoint.to_string();
        }
    }
    endpoint.to_string()
}

impl Default for BrowserManager {
    fn default() -> Self {
        Self::new(ConfigBrowserConfig::default())
    }
}

impl BrowserManager {
    pub fn new(config: ConfigBrowserConfig) -> Self {
        let headless = !Self::has_display();
        if headless {
            tracing::info!("No display detected — browser will run headless");
        }
        Self::with_headless(headless, config)
    }

    pub fn with_headless(headless: bool, config: ConfigBrowserConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(ManagerInner {
                browser: None,
                pages: HashMap::new(),
                handler_handle: None,
                headless,
                last_screenshot_hash: HashMap::new(),
                consecutive_identical_screenshots: HashMap::new(),
            })),
            config: Arc::new(config),
            events: super::events::EventLog::default(),
        }
    }

    pub(crate) fn has_display() -> bool {
        if cfg!(target_os = "macos") || cfg!(target_os = "windows") {
            true
        } else {
            std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok()
        }
    }

    pub async fn set_headless(&self, headless: bool) -> bool {
        let mut inner = self.inner.lock().await;
        if inner.headless == headless {
            return false;
        }
        if !headless && !Self::has_display() {
            tracing::warn!("Cannot switch to headed mode — no display detected. Staying headless.");
            return false;
        }
        inner.headless = headless;
        inner.pages.clear();
        inner.browser.take();
        if let Some(handle) = inner.handler_handle.take() {
            handle.abort();
        }
        tracing::info!(
            "Browser mode switched to {}",
            if headless { "headless" } else { "headed" }
        );
        true
    }

    pub async fn is_headless(&self) -> bool {
        self.inner.lock().await.headless
    }

    async fn ensure_browser(&self) -> anyhow::Result<()> {
        let mut inner = self.inner.lock().await;
        if inner.browser.is_some() && !handler_is_dead(inner.handler_handle.as_ref()) {
            return Ok(());
        }
        if inner.browser.is_some() {
            tracing::warn!(
                "browser: CDP handler task is dead — tearing down stale Browser handle and relaunching"
            );
            inner.pages.clear();
            inner.browser.take();
            if let Some(h) = inner.handler_handle.take() {
                h.abort();
            }
        }

        if let Some(ref endpoint) = self.config.cdp_endpoint {
            let resolved = normalize_cdp_endpoint(endpoint);
            tracing::info!(
                "Connecting to existing Chromium instance at {endpoint} (resolved: {resolved})"
            );
            let (browser, mut handler) = Browser::connect(&resolved).await.map_err(|e| {
                anyhow::anyhow!(
                    "Failed to connect to CDP endpoint {endpoint} (resolved {resolved}): {e}"
                )
            })?;

            let handle = tokio::spawn(async move {
                while let Some(event) = handler.next().await {
                    if event.is_err() {
                        tracing::warn!("CDP handler error, browser connection may be lost");
                        break;
                    }
                }
            });

            inner.browser = Some(browser);
            inner.handler_handle = Some(handle);
            tracing::info!("Connected to external Chromium via CDP at {endpoint}");
            return Ok(());
        }

        let mode = if inner.headless { "headless" } else { "headed" };

        let detected = detect_browser();
        let browser_name = detected
            .as_ref()
            .map(|b| b.name.as_str())
            .unwrap_or("Chrome");
        let browser_path_for_log = detected
            .as_ref()
            .map(|b| b.path.display().to_string())
            .unwrap_or_else(|| "<chromey default>".to_string());
        tracing::info!("Launching {mode} {browser_name} via CDP (binary: {browser_path_for_log})");

        let mut builder = BrowserConfig::builder();
        builder = builder.no_sandbox().window_size(1920, 1080);
        if !inner.headless {
            builder = builder.with_head().arg("--start-maximized");
        }
        builder = builder.launch_timeout(std::time::Duration::from_secs(60));
        if let Some(ref info) = detected {
            builder = builder.chrome_executable(&info.path);
        }

        let native_profile = detected.as_ref().and_then(|b| b.user_data_dir.clone());
        let used_native;
        let profile_dir = match native_profile {
            Some(p) if p.exists() && wait_for_profile_unlock(&p, 10_000).await => {
                used_native = true;
                p
            }
            _ => {
                used_native = false;
                let fallback = crate::config::opencrabs_home().join("chrome-profile");
                if !fallback.exists() {
                    let _ = std::fs::create_dir_all(&fallback);
                }
                fallback
            }
        };

        let fallback_root = crate::config::opencrabs_home().join("chrome-profile");
        if profile_dir == fallback_root {
            clean_stale_locks(&profile_dir);
        }

        tracing::info!(
            "Browser profile: {} ({})",
            profile_dir.display(),
            if used_native {
                "native — has user logins/cookies"
            } else {
                "fallback — fresh, no user state"
            },
        );
        builder = builder.user_data_dir(profile_dir);

        builder = builder
            .arg("--disable-blink-features=AutomationControlled")
            .arg("--disable-features=AutomationControlled")
            .arg("--disable-infobars")
            .arg("--disable-background-timer-throttling")
            .arg("--disable-backgrounding-occluded-windows")
            .arg("--disable-renderer-backgrounding")
            .arg("--disable-ipc-flooding-protection")
            .arg("--lang=en-US,en");

        let config = builder
            .build()
            .map_err(|e| anyhow::anyhow!("BrowserConfig error: {e}"))?;

        let (browser, mut handler) = Browser::launch(config)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to launch {browser_name}: {e}"))?;

        let handle = tokio::spawn(async move {
            while let Some(event) = handler.next().await {
                if event.is_err() {
                    tracing::warn!("CDP handler error, browser connection may be lost");
                    break;
                }
            }
        });

        inner.browser = Some(browser);
        inner.handler_handle = Some(handle);
        tracing::info!("{mode} {browser_name} launched successfully");
        Ok(())
    }

    pub async fn get_or_create_session_page(&self, session_id: uuid::Uuid) -> anyhow::Result<Page> {
        self.get_or_create_page(Some(&Self::page_name_for_session(session_id)))
            .await
    }

    pub(crate) fn page_name_for_session(session_id: uuid::Uuid) -> String {
        format!("session-{}", session_id)
    }

    pub async fn get_or_create_page(&self, name: Option<&str>) -> anyhow::Result<Page> {
        self.ensure_browser().await?;
        let session_name = name.unwrap_or("default").to_string();

        let mut inner = self.inner.lock().await;
        if let Some(page) = inner.pages.get(&session_name) {
            return Ok(page.clone());
        }

        let browser = inner
            .browser
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Browser not initialized"))?;

        let page = browser
            .new_page("about:blank")
            .await
            .map_err(|e| anyhow::anyhow!("Failed to create page: {e}"))?;

        Self::install_stealth_on_new_document(&page).await;

        super::events::attach_page_listeners(&page, self.events.clone());

        inner.pages.insert(session_name, page.clone());
        Ok(page)
    }

    async fn install_stealth_on_new_document(page: &Page) {
        if let Err(e) = page
            .add_script_to_evaluate_on_new_document(Some(STEALTH_JS.to_string()))
            .await
        {
            tracing::warn!("Stealth JS injection failed: {e}");
        }
    }

    pub async fn attach_screenshot(
        &self,
        session_id: uuid::Uuid,
        result: &mut crate::tools::ToolResult,
    ) {
        match self.take_screenshot_for_session(session_id).await {
            Some(img) => {
                result.images.push(img);
                result
                    .metadata
                    .insert("screenshot".to_string(), "ok".to_string());
            }
            None => {
                result
                    .output
                    .push_str("\n\n[screenshot unavailable — the page may not be rendered yet]");
                result
                    .metadata
                    .insert("screenshot".to_string(), "failed".to_string());
            }
        }
    }

    pub async fn take_screenshot_for_session(
        &self,
        session_id: uuid::Uuid,
    ) -> Option<(String, String)> {
        let key = Self::page_name_for_session(session_id);
        let page = {
            let inner = self.inner.lock().await;
            inner.pages.get(&key)?.clone()
        };
        let bytes = page
            .screenshot(
                chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotParams::builder()
                    .format(
                        chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat::Png,
                    )
                    .build(),
            )
            .await
            .ok()?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some(("image/png".to_string(), b64))
    }

    pub async fn take_screenshot(&self) -> Option<(String, String)> {
        let page = {
            let inner = self.inner.lock().await;
            inner.pages.get("default")?.clone()
        };
        let bytes = page
            .screenshot(
                chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotParams::builder()
                    .format(
                        chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat::Png,
                    )
                    .build(),
            )
            .await
            .ok()?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Some(("image/png".to_string(), b64))
    }

    pub async fn close_page(&self, name: &str) -> CloseOutcome {
        let removed = {
            let mut inner = self.inner.lock().await;
            inner.pages.remove(name)
        };
        let Some(page) = removed else {
            return CloseOutcome::NothingOpen;
        };
        match page.close().await {
            Ok(_) => CloseOutcome::Closed,
            Err(e) => {
                tracing::warn!(
                    "browser: CDP close_target failed for page '{name}' \
                     (tab may already be closed externally): {e}"
                );
                CloseOutcome::Failed
            }
        }
    }

    pub async fn close_page_for_session(&self, session_id: uuid::Uuid) -> CloseOutcome {
        self.close_page(&Self::page_name_for_session(session_id))
            .await
    }

    pub async fn list_pages(&self) -> Vec<String> {
        let inner = self.inner.lock().await;
        inner.pages.keys().cloned().collect()
    }

    pub fn hash_screenshot_bytes(bytes: &[u8]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        h.finish()
    }

    pub async fn last_screenshot_hash(&self, session_id: uuid::Uuid) -> Option<u64> {
        self.inner
            .lock()
            .await
            .last_screenshot_hash
            .get(&session_id)
            .copied()
    }

    pub async fn set_last_screenshot_hash(&self, session_id: uuid::Uuid, hash: u64) {
        self.inner
            .lock()
            .await
            .last_screenshot_hash
            .insert(session_id, hash);
    }

    pub async fn increment_identical_screenshot_count(&self, session_id: uuid::Uuid) -> u32 {
        let mut inner = self.inner.lock().await;
        let count = inner
            .consecutive_identical_screenshots
            .entry(session_id)
            .or_insert(0);
        *count += 1;
        *count
    }

    pub async fn reset_identical_screenshot_count(&self, session_id: uuid::Uuid) {
        self.inner
            .lock()
            .await
            .consecutive_identical_screenshots
            .remove(&session_id);
    }

    pub fn drain_recent_events(&self) -> Option<String> {
        self.events.take_formatted()
    }

    pub async fn oopif_pages(
        &self,
        session_id: uuid::Uuid,
    ) -> anyhow::Result<Vec<(String, String, Page)>> {
        use chromiumoxide::cdp::browser_protocol::page::GetFrameTreeParams;

        let page = self.get_or_create_session_page(session_id).await?;
        let tree = page
            .execute(GetFrameTreeParams::default())
            .await?
            .result
            .frame_tree;

        let main_origin = origin_of(&tree.frame.url);
        let mut cross: Vec<(String, String)> = Vec::new();
        collect_cross_origin(&tree, &main_origin, &mut cross);

        if cross.is_empty() {
            return Ok(Vec::new());
        }

        let mut inner = self.inner.lock().await;
        let browser = inner
            .browser
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Browser not initialized"))?;
        let targets = browser.fetch_targets().await?;
        let mut out = Vec::new();
        for (label, url) in cross {
            let target = targets
                .iter()
                .find(|t| t.r#type == "iframe" && t.url == url);
            if let Some(t) = target {
                match browser.get_page(t.target_id.clone()).await {
                    Ok(p) => out.push((label, url, p)),
                    Err(e) => {
                        tracing::debug!("browser: OOPIF page resolve failed for {url}: {e}")
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn oopif_page_by_label(
        &self,
        session_id: uuid::Uuid,
        label: &str,
    ) -> anyhow::Result<Option<Page>> {
        Ok(self
            .oopif_pages(session_id)
            .await?
            .into_iter()
            .find(|(l, _, _)| l == label)
            .map(|(_, _, p)| p))
    }

    pub async fn identical_screenshot_count(&self, session_id: uuid::Uuid) -> u32 {
        self.inner
            .lock()
            .await
            .consecutive_identical_screenshots
            .get(&session_id)
            .copied()
            .unwrap_or(0)
    }

    pub async fn shutdown(&self) {
        let mut inner = self.inner.lock().await;
        inner.pages.clear();
        inner.browser.take();
        if let Some(handle) = inner.handler_handle.take() {
            handle.abort();
        }
        tracing::info!("Browser shut down");
    }
}

pub(crate) struct BrowserInfo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    user_data_dir: Option<PathBuf>,
}

pub(crate) struct BrowserCandidate {
    name: &'static str,
    #[cfg(target_os = "macos")]
    bundle_id: &'static str,
    #[cfg(target_os = "linux")]
    desktop_file: &'static str,
    #[cfg(target_os = "windows")]
    prog_id: &'static str,
    paths: &'static [&'static str],
    which_names: &'static [&'static str],
    #[cfg(target_os = "macos")]
    profile_dir: Option<&'static str>,
    #[cfg(target_os = "linux")]
    profile_dir: Option<&'static str>,
    #[cfg(target_os = "windows")]
    profile_dir: Option<&'static str>,
}

pub(crate) fn known_browsers() -> Vec<BrowserCandidate> {
    vec![
        BrowserCandidate {
            name: "Google Chrome",
            #[cfg(target_os = "macos")]
            bundle_id: "com.google.chrome",
            #[cfg(target_os = "linux")]
            desktop_file: "google-chrome.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "ChromeHTML",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]
            } else if cfg!(target_os = "windows") {
                &[
                    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
                ]
            } else {
                &["/usr/bin/google-chrome-stable", "/usr/bin/google-chrome"]
            },
            which_names: &["google-chrome-stable", "google-chrome"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("Google/Chrome"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("google-chrome"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"Google\Chrome\User Data"),
        },
        BrowserCandidate {
            name: "Brave",
            #[cfg(target_os = "macos")]
            bundle_id: "com.brave.Browser",
            #[cfg(target_os = "linux")]
            desktop_file: "brave-browser.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "BraveHTML",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"]
            } else if cfg!(target_os = "windows") {
                &[r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"]
            } else {
                &[
                    "/usr/bin/brave-browser",
                    "/usr/bin/brave",
                    "/opt/brave.com/brave/brave",
                ]
            },
            which_names: &["brave-browser", "brave"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("BraveSoftware/Brave-Browser"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("BraveSoftware/Brave-Browser"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"BraveSoftware\Brave-Browser\User Data"),
        },
        BrowserCandidate {
            name: "Microsoft Edge",
            #[cfg(target_os = "macos")]
            bundle_id: "com.microsoft.edgemac",
            #[cfg(target_os = "linux")]
            desktop_file: "microsoft-edge.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "MSEdgeHTM",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"]
            } else if cfg!(target_os = "windows") {
                &[
                    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
                    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                ]
            } else {
                &["/usr/bin/microsoft-edge", "/opt/microsoft/msedge/msedge"]
            },
            which_names: &["microsoft-edge", "msedge"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("Microsoft Edge"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("microsoft-edge"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"Microsoft\Edge\User Data"),
        },
        BrowserCandidate {
            name: "Arc",
            #[cfg(target_os = "macos")]
            bundle_id: "company.thebrowser.Browser",
            #[cfg(target_os = "linux")]
            desktop_file: "",
            #[cfg(target_os = "windows")]
            prog_id: "",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Arc.app/Contents/MacOS/Arc"]
            } else {
                &[]
            },
            which_names: &[],
            #[cfg(target_os = "macos")]
            profile_dir: Some("Arc/User Data"),
            #[cfg(target_os = "linux")]
            profile_dir: None,
            #[cfg(target_os = "windows")]
            profile_dir: None,
        },
        BrowserCandidate {
            name: "Vivaldi",
            #[cfg(target_os = "macos")]
            bundle_id: "com.vivaldi.Vivaldi",
            #[cfg(target_os = "linux")]
            desktop_file: "vivaldi-stable.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "VivaldiHTM",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Vivaldi.app/Contents/MacOS/Vivaldi"]
            } else if cfg!(target_os = "windows") {
                &[r"C:\Program Files\Vivaldi\Application\vivaldi.exe"]
            } else {
                &["/usr/bin/vivaldi", "/opt/vivaldi/vivaldi"]
            },
            which_names: &["vivaldi"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("Vivaldi"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("vivaldi"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"Vivaldi\User Data"),
        },
        BrowserCandidate {
            name: "Opera",
            #[cfg(target_os = "macos")]
            bundle_id: "com.operasoftware.Opera",
            #[cfg(target_os = "linux")]
            desktop_file: "opera.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "OperaStable",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Opera.app/Contents/MacOS/Opera"]
            } else if cfg!(target_os = "windows") {
                &[r"C:\Program Files\Opera\launcher.exe"]
            } else {
                &["/usr/bin/opera"]
            },
            which_names: &["opera"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("com.operasoftware.Opera"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("opera"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"Opera Software\Opera Stable"),
        },
        BrowserCandidate {
            name: "Chromium",
            #[cfg(target_os = "macos")]
            bundle_id: "org.chromium.Chromium",
            #[cfg(target_os = "linux")]
            desktop_file: "chromium-browser.desktop",
            #[cfg(target_os = "windows")]
            prog_id: "ChromiumHTM",
            paths: if cfg!(target_os = "macos") {
                &["/Applications/Chromium.app/Contents/MacOS/Chromium"]
            } else if cfg!(target_os = "windows") {
                &[r"C:\Program Files\Chromium\Application\chrome.exe"]
            } else {
                &["/usr/bin/chromium-browser", "/usr/bin/chromium"]
            },
            which_names: &["chromium-browser", "chromium"],
            #[cfg(target_os = "macos")]
            profile_dir: Some("Chromium"),
            #[cfg(target_os = "linux")]
            profile_dir: Some("chromium"),
            #[cfg(target_os = "windows")]
            profile_dir: Some(r"Chromium\User Data"),
        },
    ]
}

fn find_executable(candidate: &BrowserCandidate) -> Option<PathBuf> {
    for path in candidate.paths {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }
    for name in candidate.which_names {
        if let Ok(p) = which::which(name) {
            return Some(p);
        }
    }
    None
}

fn resolve_profile_dir(candidate: &BrowserCandidate) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let base = dirs::home_dir()?.join("Library/Application Support");
    #[cfg(target_os = "linux")]
    let base = dirs::config_dir()?;
    #[cfg(target_os = "windows")]
    let base = dirs::data_local_dir()?;

    let rel = candidate.profile_dir?;
    let dir = base.join(rel);
    if dir.exists() { Some(dir) } else { None }
}

pub(crate) fn is_profile_locked(profile_dir: &std::path::Path) -> bool {
    let lock = profile_dir.join("SingletonLock");
    if lock.exists() {
        return true;
    }
    let lock2 = profile_dir.join("Lock");
    if lock2.exists() {
        return true;
    }
    profile_dir.join("SingletonSocket").exists()
}

pub(crate) const LOCK_FILES: &[&str] = &["SingletonLock", "SingletonSocket", "Lock"];

pub(crate) const STEALTH_JS: &str = r#"
    // Hide navigator.webdriver
    Object.defineProperty(navigator, 'webdriver', { get: () => undefined });

    // Fake chrome.runtime (present in real Chrome, missing in automation)
    if (!window.chrome) { window.chrome = {}; }
    if (!window.chrome.runtime) {
        window.chrome.runtime = {
            connect: function() {},
            sendMessage: function() {},
            id: undefined
        };
    }

    // Fake plugins array (headless has 0 plugins)
    Object.defineProperty(navigator, 'plugins', {
        get: () => [
            { name: 'Chrome PDF Plugin', filename: 'internal-pdf-viewer' },
            { name: 'Chrome PDF Viewer', filename: 'mhjfbmdgcfjbbpaeojofohoefgiehjai' },
            { name: 'Native Client', filename: 'internal-nacl-plugin' }
        ]
    });

    // Fake languages
    Object.defineProperty(navigator, 'languages', {
        get: () => ['en-US', 'en']
    });

    // Remove automation-related properties from navigator
    const originalQuery = window.navigator.permissions.query;
    window.navigator.permissions.query = (parameters) =>
        parameters.name === 'notifications'
            ? Promise.resolve({ state: Notification.permission })
            : originalQuery(parameters);
"#;

pub(crate) fn handler_is_dead(handle: Option<&tokio::task::JoinHandle<()>>) -> bool {
    handle.map(|h| h.is_finished()).unwrap_or(true)
}

pub(crate) async fn wait_for_profile_unlock(profile_dir: &std::path::Path, cap_ms: u64) -> bool {
    let mut waited_ms: u64 = 0;
    let mut delay_ms: u64 = 250;
    loop {
        if !is_profile_locked(profile_dir) {
            return true;
        }
        if waited_ms >= cap_ms {
            tracing::debug!(
                "browser: profile {} still locked after {}ms — caller falls back",
                profile_dir.display(),
                waited_ms
            );
            return false;
        }
        let step = delay_ms.min(cap_ms.saturating_sub(waited_ms));
        tracing::debug!(
            "browser: profile {} locked, retrying in {}ms",
            profile_dir.display(),
            step
        );
        tokio::time::sleep(std::time::Duration::from_millis(step)).await;
        waited_ms += step;
        delay_ms = (delay_ms * 2).min(4000);
    }
}

pub(crate) fn clean_stale_locks(profile_dir: &std::path::Path) {
    for name in LOCK_FILES {
        let path = profile_dir.join(name);
        if path.exists()
            && let Err(e) = std::fs::remove_file(&path)
        {
            tracing::warn!(
                "browser: failed to clean stale lock {}: {}",
                path.display(),
                e
            );
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn detect_default_browser_id() -> Option<String> {
    let output = std::process::Command::new("defaults")
        .args([
            "read",
            "com.apple.LaunchServices/com.apple.launchservices.secure",
            "LSHandlers",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_ls_handlers(&text)
}

#[cfg(target_os = "macos")]
pub(crate) fn parse_ls_handlers(text: &str) -> Option<String> {
    fn parse_value(line: &str) -> Option<String> {
        let eq = line.find('=')?;
        let rest = line[eq + 1..].trim().trim_end_matches(';').trim();
        let unquoted = rest.trim_matches('"').trim();
        if unquoted.is_empty() {
            None
        } else {
            Some(unquoted.to_string())
        }
    }

    let mut depth: i32 = 0;
    let mut block_scheme: Option<String> = None;
    let mut block_content_type: Option<String> = None;
    let mut block_role: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();

        if depth == 1 {
            if trimmed.starts_with("LSHandlerURLScheme") {
                block_scheme = parse_value(trimmed);
            } else if trimmed.starts_with("LSHandlerContentType") {
                block_content_type = parse_value(trimmed);
            } else if trimmed.starts_with("LSHandlerRoleAll") {
                block_role = parse_value(trimmed);
            }
        }

        depth += trimmed.matches('{').count() as i32;
        depth -= trimmed.matches('}').count() as i32;

        if depth == 0 {
            let scheme = block_scheme.take();
            let content_type = block_content_type.take();
            let role = block_role.take();
            let is_web_default = scheme.as_deref().map(|s| s.eq_ignore_ascii_case("https"))
                == Some(true)
                || content_type.as_deref() == Some("com.apple.default-app.web-browser");
            if is_web_default
                && let Some(r) = role
                && r != "-"
            {
                return Some(r.to_lowercase());
            }
        }
    }

    None
}

#[cfg(target_os = "linux")]
pub(crate) fn detect_default_browser_id() -> Option<String> {
    let output = std::process::Command::new("xdg-settings")
        .args(["get", "default-web-browser"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_xdg_default_browser(&text)
}

#[cfg(target_os = "linux")]
pub(crate) fn parse_xdg_default_browser(text: &str) -> Option<String> {
    let trimmed = text.trim().to_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn detect_default_browser_id() -> Option<String> {
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKEY_CURRENT_USER\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
            "/v", "ProgId",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_windows_reg_prog_id(&text)
}

#[cfg(target_os = "windows")]
pub(crate) fn parse_windows_reg_prog_id(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("ProgId") || trimmed.contains("    ProgId    ") {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() >= 3 {
                return Some(parts.last().unwrap().to_lowercase());
            }
        }
    }
    None
}

pub(crate) fn id_matches_default(candidate_id: &str, default_id: &str) -> bool {
    candidate_id.eq_ignore_ascii_case(default_id)
}

fn matches_default(candidate: &BrowserCandidate, default_id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        id_matches_default(candidate.bundle_id, default_id)
    }
    #[cfg(target_os = "linux")]
    {
        id_matches_default(candidate.desktop_file, default_id)
    }
    #[cfg(target_os = "windows")]
    {
        id_matches_default(candidate.prog_id, default_id)
    }
}

pub(crate) fn detect_browser() -> Option<BrowserInfo> {
    let browsers = known_browsers();

    if let Some(default_id) = detect_default_browser_id() {
        tracing::debug!("Default browser identifier: {default_id}");
        for candidate in &browsers {
            if matches_default(candidate, &default_id)
                && let Some(path) = find_executable(candidate)
            {
                tracing::info!(
                    "Default browser detected: {} ({})",
                    candidate.name,
                    default_id
                );
                return Some(BrowserInfo {
                    name: candidate.name.to_string(),
                    path,
                    user_data_dir: resolve_profile_dir(candidate),
                });
            }
        }
        tracing::debug!("Default browser '{default_id}' is not Chromium-based or not found");
    }

    for candidate in &browsers {
        if let Some(path) = find_executable(candidate) {
            tracing::info!("Found Chromium browser: {}", candidate.name);
            return Some(BrowserInfo {
                name: candidate.name.to_string(),
                path,
                user_data_dir: resolve_profile_dir(candidate),
            });
        }
    }

    tracing::warn!("No Chromium-based browser found on system");
    None
}

pub(crate) fn split_frame_selector(selector: &str) -> Option<(String, String)> {
    let rest = selector.strip_prefix('f')?;
    let digits_end = rest.find(':')?;
    let digits = &rest[..digits_end];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let tail = &rest[digits_end + 1..];
    if tail.is_empty() {
        return None;
    }
    Some((format!("f{digits}"), tail.to_string()))
}

pub(crate) fn origin_of(url: &str) -> String {
    url::Url::parse(url)
        .map(|u| match u.port() {
            Some(p) => format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or(""), p),
            None => format!("{}://{}", u.scheme(), u.host_str().unwrap_or("")),
        })
        .unwrap_or_else(|_| url.to_string())
}

pub(crate) fn collect_cross_origin(
    node: &chromiumoxide::cdp::browser_protocol::page::FrameTree,
    main_origin: &str,
    out: &mut Vec<(String, String)>,
) {
    if let Some(children) = &node.child_frames {
        for child in children {
            if origin_of(&child.frame.url) != main_origin {
                let label = format!("f{}", out.len() + 1);
                out.push((label, child.frame.url.clone()));
            }
            collect_cross_origin(child, main_origin, out);
        }
    }
}

pub(crate) async fn resolve_element(
    page: &Page,
    selector: &str,
) -> std::result::Result<chromiumoxide::element::Element, chromiumoxide::error::CdpError> {
    match page.find_element(selector).await {
        Ok(el) => Ok(el),
        Err(light_err) => match page.find_elements_pierced(selector).await {
            Ok(mut els) if !els.is_empty() => Ok(els.remove(0)),
            _ => Err(light_err),
        },
    }
}
