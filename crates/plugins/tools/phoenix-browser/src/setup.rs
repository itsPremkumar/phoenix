//! Automatic Obscura download and install (feature `download`).
//!
//! One function does the whole setup: [`ensure_obscura`] resolves the release
//! asset for the current platform from the Obscura GitHub releases, downloads it
//! once into the Phoenix data directory, extracts the single `obscura` binary,
//! and returns its path. Subsequent calls are a no-op. Every step can be
//! overridden: `PHOENIX_OBSCURA_BIN` points at an existing binary,
//! `PHOENIX_OBSCURA_VERSION` pins a different release, and `download` can be
//! disabled entirely in [`crate::engine::LaunchSpec`].
//!
//! # Asset naming
//!
//! Releases follow `obscura-{arch}-{os}[-no-render][-stealth].{zip|tar.gz}` —
//! e.g. `obscura-x86_64-windows.zip` or `obscura-aarch64-macos-stealth.tar.gz`.

use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::engine::{ObscuraVariant, SetupError};

/// The Obscura release repository.
pub const OBSCURA_REPO: &str = "h4ckf0r0day/obscura";
/// The release this crate was tested against (`"latest"` follows HEAD).
pub const OBSCURA_DEFAULT_VERSION: &str = "v0.2.5";

/// One release asset as reported by the GitHub API.
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    /// Download URL (expires; only valid immediately after fetch).
    pub browser_download_url: String,
    pub size: u64,
}

/// One GitHub release.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub assets: Vec<ReleaseAsset>,
}

/// The platform descriptor used for asset selection (`{arch}-{os}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub arch: &'static str,
    pub os: &'static str,
    /// Archive extension the release uses for this OS.
    pub archive_extension: &'static str,
}

impl Platform {
    /// The platform of the running binary.
    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "windows" => ("windows", "zip"),
            "macos" => ("macos", "tar.gz"),
            "linux" => ("linux", "tar.gz"),
            other => (other, "tar.gz"),
        };
        Self {
            arch: std::env::consts::ARCH,
            os: os.0,
            archive_extension: os.1,
        }
    }

    /// The exact asset name for a variant, e.g. `obscura-x86_64-windows.zip`.
    pub fn asset_name(&self, variant: ObscuraVariant) -> String {
        let suffix = variant.asset_suffix();
        let suffix = if suffix.is_empty() {
            String::new()
        } else {
            format!("-{suffix}")
        };
        format!(
            "obscura-{}-{}{}.{}",
            self.arch, self.os, suffix, self.archive_extension
        )
    }
}

/// Pick the release asset matching the platform and variant.
pub fn select_asset<'a>(
    release: &'a Release,
    platform: &Platform,
    variant: ObscuraVariant,
) -> Result<&'a ReleaseAsset, SetupError> {
    let wanted = platform.asset_name(variant);
    release
        .assets
        .iter()
        .find(|asset| asset.name == wanted)
        .ok_or_else(|| {
            let available = release
                .assets
                .iter()
                .map(|asset| asset.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            SetupError::AssetNotFound { wanted, available }
        })
}

/// Fetch release metadata from a GitHub repository (`"latest"` resolves the
/// newest release).
pub async fn fetch_github_release(repo: &str, version: &str) -> Result<Release, SetupError> {
    let url = match version {
        "latest" => format!("https://api.github.com/repos/{repo}/releases/latest"),
        tag => format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
    };
    let response = reqwest::Client::new()
        .get(&url)
        .header("User-Agent", "phoenix-browser")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SetupError::Network(format!(
            "release lookup for '{version}' returned {}",
            response.status()
        )));
    }
    response
        .json()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))
}

/// Fetch the Obscura release metadata for a tag (`"latest"` resolves the newest release).
pub async fn fetch_release(version: &str) -> Result<Release, SetupError> {
    fetch_github_release(OBSCURA_REPO, version).await
}

/// The shared browser data root (`%LOCALAPPDATA%\phoenix\browsers` on Windows,
/// `~/.local/share/phoenix/browsers` elsewhere, honouring `XDG_DATA_HOME` and
/// `PHOENIX_BROWSER_INSTALL_DIR`).
pub fn browser_data_root() -> PathBuf {
    if let Ok(dir) = std::env::var("PHOENIX_BROWSER_INSTALL_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("phoenix").join("browsers");
        }
    }
    let data_home = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .ok()
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    data_home.join("phoenix").join("browsers")
}

/// The directory Obscura is installed into:
/// `%LOCALAPPDATA%\phoenix\browsers\obscura` on Windows,
/// `~/.local/share/phoenix/browsers/obscura` elsewhere
/// (honouring `XDG_DATA_HOME`). An explicit `install_dir` overrides all of it.
pub fn default_install_dir() -> PathBuf {
    browser_data_root().join("obscura")
}

/// An installed Obscura binary: `install_dir/<version>/<binary name>`.
pub fn installed_binary(install_dir: &Path, version: &str) -> PathBuf {
    let binary = if cfg!(windows) {
        "obscura.exe"
    } else {
        "obscura"
    };
    install_dir.join(version).join(binary)
}

/// Resolve the Obscura binary, downloading and installing it when missing.
///
/// Order: `PHOENIX_OBSCURA_BIN` → an already-installed binary → download the
/// pinned release → error.
pub async fn ensure_obscura(
    install_dir: &Path,
    version: &str,
    variant: ObscuraVariant,
) -> Result<PathBuf, SetupError> {
    // An explicit override always wins.
    if let Ok(path) = std::env::var("PHOENIX_OBSCURA_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(SetupError::BinaryOverrideMissing(path));
    }
    let version = match std::env::var("PHOENIX_OBSCURA_VERSION") {
        Ok(pinned) if !pinned.trim().is_empty() => pinned,
        _ => version.to_owned(),
    };
    let binary = installed_binary(install_dir, &version);
    if binary.is_file() {
        return Ok(binary);
    }
    #[cfg(feature = "download")]
    {
        download_and_install(install_dir, &version, variant).await?;
        if binary.is_file() {
            return Ok(binary);
        }
        Err(SetupError::ArchiveLayout(
            "the archive did not contain an obscura binary".into(),
        ))
    }
    #[cfg(not(feature = "download"))]
    Err(SetupError::NotInstalled { expected: binary })
}

/// Download the release asset and install the binary into
/// `install_dir/<version>/`.
#[cfg(feature = "download")]
pub async fn download_and_install(
    install_dir: &Path,
    version: &str,
    variant: ObscuraVariant,
) -> Result<PathBuf, SetupError> {
    let release = fetch_release(version).await?;
    let platform = Platform::current();
    let asset = select_asset(&release, &platform, variant)?;
    tracing::info!(asset = %asset.name, version = %release.tag_name, "downloading obscura");
    let bytes = download_bytes(&asset.browser_download_url).await?;

    let target_dir = install_dir.join(&release.tag_name);
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|error| SetupError::Io(error.to_string()))?;
    extract_binary(&asset.name, &bytes, &target_dir)?;
    let binary = installed_binary(install_dir, &release.tag_name);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| SetupError::Io(error.to_string()))?;
    }
    tracing::info!(binary = %binary.display(), "obscura installed");
    Ok(binary)
}

/// Extract the `obscura` binary from the archive into `target_dir`.
#[cfg(feature = "download")]
pub fn extract_binary(
    asset_name: &str,
    bytes: &[u8],
    target_dir: &Path,
) -> Result<PathBuf, SetupError> {
    if asset_name.ends_with(".zip") {
        extract_zip(bytes, target_dir)
    } else if asset_name.ends_with(".tar.gz") {
        extract_tar_gz(bytes, target_dir)
    } else {
        Err(SetupError::ArchiveLayout(format!(
            "unrecognized archive format for '{asset_name}'"
        )))
    }
}

#[cfg(feature = "download")]
fn extract_zip(bytes: &[u8], target_dir: &Path) -> Result<PathBuf, SetupError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
        let name = entry.name().to_owned();
        let file_name = name.rsplit('/').next().unwrap_or(&name);
        let is_binary = file_name == "obscura.exe" || file_name == "obscura";
        if !entry.is_file() || !is_binary {
            continue;
        }
        let target = target_dir.join(file_name);
        let mut out =
            std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
        return Ok(target);
    }
    Err(SetupError::ArchiveLayout(
        "the zip archive contained no obscura binary".into(),
    ))
}

#[cfg(feature = "download")]
fn extract_tar_gz(bytes: &[u8], target_dir: &Path) -> Result<PathBuf, SetupError> {
    let decoder = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
        let path = entry
            .path()
            .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?
            .to_path_buf();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let is_binary = file_name == "obscura";
        if !entry.header().entry_type().is_file() || !is_binary {
            continue;
        }
        let target = target_dir.join(file_name);
        let mut out =
            std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
        return Ok(target);
    }
    Err(SetupError::ArchiveLayout(
        "the tar archive contained no obscura binary".into(),
    ))
}

// ---------------------------------------------------------------------------
// chrome-headless-shell (Chrome for Testing) — the CDP-complete engine
// ---------------------------------------------------------------------------

/// Google's official Chrome-for-Testing manifest (last-known-good versions and
/// download URLs per channel and platform).
pub const CHROME_FOR_TESTING_MANIFEST: &str =
    "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";
const CHROME_FOR_TESTING_STORAGE: &str = "https://storage.googleapis.com/chrome-for-testing-public";

/// The Chrome-for-Testing manifest shape (only the fields we consume).
#[derive(Debug, Clone, Deserialize)]
pub struct CfTManifest {
    pub channels: std::collections::BTreeMap<String, CfTChannel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfTChannel {
    pub version: String,
    pub downloads: std::collections::BTreeMap<String, Vec<CfTDownload>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfTDownload {
    pub platform: String,
    pub url: String,
}

impl Platform {
    /// The Chrome-for-Testing platform key for this machine
    /// (`win64`, `mac-arm64`, `mac-x64`, `linux64`, `linux-arm64`).
    pub fn cft_platform(&self) -> &'static str {
        match (self.os, self.arch) {
            ("windows", _) => "win64",
            ("macos", "aarch64") => "mac-arm64",
            ("macos", _) => "mac-x64",
            ("linux", "aarch64") => "linux-arm64",
            _ => "linux64",
        }
    }
}

/// Resolve the chrome-headless-shell download for a version. `"latest"`
/// consults the CfT manifest (Stable channel); a pinned version constructs the
/// deterministic storage URL directly.
pub async fn fetch_headless_shell_download(
    version: &str,
) -> Result<(String, CfTDownload), SetupError> {
    let platform_key = Platform::current().cft_platform();
    if version == "latest" {
        let response = reqwest::Client::new()
            .get(CHROME_FOR_TESTING_MANIFEST)
            .header("User-Agent", "phoenix-browser")
            .send()
            .await
            .map_err(|error| SetupError::Network(error.to_string()))?;
        let manifest: CfTManifest = response
            .json()
            .await
            .map_err(|error| SetupError::Network(error.to_string()))?;
        let channel = manifest
            .channels
            .get("Stable")
            .ok_or_else(|| SetupError::Network("CfT manifest has no Stable channel".into()))?;
        let entry = channel
            .downloads
            .get("chrome-headless-shell")
            .and_then(|downloads| {
                downloads
                    .iter()
                    .find(|download| download.platform == platform_key)
            })
            .ok_or_else(|| {
                SetupError::Network(format!(
                    "chrome-headless-shell has no {platform_key} download in the CfT manifest"
                ))
            })?;
        Ok((channel.version.clone(), entry.clone()))
    } else {
        Ok((
            version.to_owned(),
            CfTDownload {
                platform: platform_key.to_owned(),
                url: format!(
                    "{CHROME_FOR_TESTING_STORAGE}/{version}/{platform_key}/chrome-headless-shell-{platform_key}.zip"
                ),
            },
        ))
    }
}

/// The default chrome-headless-shell install directory.
pub fn headless_shell_install_dir() -> PathBuf {
    browser_data_root().join("chrome-headless-shell")
}

/// An installed chrome-headless-shell binary. Chrome for Testing ships a
/// *directory* distribution — the binary needs `icudtl.dat`,
/// `v8_context_snapshot.bin` and friends next to it — so the install path is
/// `install_dir/<version>/chrome-headless-shell-<platform>/<binary>`.
pub fn headless_shell_binary(install_dir: &Path, version: &str) -> PathBuf {
    let binary = if cfg!(windows) {
        "chrome-headless-shell.exe"
    } else {
        "chrome-headless-shell"
    };
    install_dir
        .join(version)
        .join(format!(
            "chrome-headless-shell-{}",
            Platform::current().cft_platform()
        ))
        .join(binary)
}

/// Resolve the chrome-headless-shell binary, downloading and installing it
/// when missing. Override: `PHOENIX_CHROME_HEADLESS_SHELL_BIN`.
pub async fn ensure_chrome_headless_shell(
    install_dir: &Path,
    version: &str,
) -> Result<PathBuf, SetupError> {
    if let Ok(path) = std::env::var("PHOENIX_CHROME_HEADLESS_SHELL_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(SetupError::BinaryOverrideMissing(path));
    }
    let binary = headless_shell_binary(install_dir, version);
    if binary.is_file() {
        return Ok(binary);
    }
    #[cfg(feature = "download")]
    {
        let installed = download_and_install_headless_shell(install_dir, version).await?;
        Ok(installed)
    }
    #[cfg(not(feature = "download"))]
    Err(SetupError::NotInstalled { expected: binary })
}

/// Download and install chrome-headless-shell into `install_dir/<version>/`.
#[cfg(feature = "download")]
pub async fn download_and_install_headless_shell(
    install_dir: &Path,
    version: &str,
) -> Result<PathBuf, SetupError> {
    let (resolved_version, download) = fetch_headless_shell_download(version).await?;
    tracing::info!(version = %resolved_version, platform = %download.platform, "downloading chrome-headless-shell");
    let bytes = download_bytes(&download.url).await?;
    let target_dir = install_dir.join(&resolved_version);
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|error| SetupError::Io(error.to_string()))?;
    // chrome-headless-shell is a directory distribution: everything in the
    // archive (ICU data, V8 snapshot, ...) must land next to the binary.
    extract_all_zip(&bytes, &target_dir)?;
    let binary = headless_shell_binary(install_dir, &resolved_version);
    if !binary.is_file() {
        return Err(SetupError::ArchiveLayout(format!(
            "the archive did not produce {}",
            binary.display()
        )));
    }
    mark_executable(&binary)?;
    tracing::info!(binary = %binary.display(), "chrome-headless-shell installed");
    Ok(binary)
}

// ---------------------------------------------------------------------------
// Lightpanda — the lightweight CDP engine for AI agents
// ---------------------------------------------------------------------------

/// The Lightpanda repository (releases carry raw binaries, no archives).
pub const LIGHTPANDA_REPO: &str = "lightpanda-io/browser";
/// The Lightpanda release this crate was tested against.
pub const LIGHTPANDA_DEFAULT_VERSION: &str = "1.0.2";

impl Platform {
    /// The Lightpanda release asset name for this machine; Lightpanda ships no
    /// Windows builds, so Windows yields `None`.
    pub fn lightpanda_asset_name(&self) -> Option<String> {
        match self.os {
            "windows" => None,
            "macos" => Some(format!("lightpanda-{}-macos", self.arch)),
            _ => Some(format!("lightpanda-{}-linux", self.arch)),
        }
    }
}

/// The default Lightpanda install directory.
pub fn lightpanda_install_dir() -> PathBuf {
    browser_data_root().join("lightpanda")
}

/// An installed Lightpanda binary: `install_dir/<version>/<binary>`.
pub fn lightpanda_binary(install_dir: &Path, version: &str) -> PathBuf {
    let binary = if cfg!(windows) {
        "lightpanda.exe"
    } else {
        "lightpanda"
    };
    install_dir.join(version).join(binary)
}

/// Resolve the Lightpanda binary, downloading and installing it when missing.
/// Override: `PHOENIX_LIGHTPANDA_BIN`. Note Lightpanda publishes no Windows
/// builds; on Windows this resolves only via the override or an error.
pub async fn ensure_lightpanda(install_dir: &Path, version: &str) -> Result<PathBuf, SetupError> {
    if let Ok(path) = std::env::var("PHOENIX_LIGHTPANDA_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(SetupError::BinaryOverrideMissing(path));
    }
    let binary = lightpanda_binary(install_dir, version);
    if binary.is_file() {
        return Ok(binary);
    }
    #[cfg(feature = "download")]
    {
        let installed = download_and_install_lightpanda(install_dir, version).await?;
        Ok(installed)
    }
    #[cfg(not(feature = "download"))]
    Err(SetupError::NotInstalled { expected: binary })
}

/// Download and install Lightpanda into `install_dir/<version>/`. Its release
/// assets are bare binaries, so this is a plain download, not an extraction.
#[cfg(feature = "download")]
pub async fn download_and_install_lightpanda(
    install_dir: &Path,
    version: &str,
) -> Result<PathBuf, SetupError> {
    let release = fetch_github_release(LIGHTPANDA_REPO, version).await?;
    let platform = Platform::current();
    let wanted = platform
        .lightpanda_asset_name()
        .ok_or_else(|| SetupError::AssetNotFound {
            wanted: "lightpanda-<arch>-windows (does not exist upstream)".into(),
            available: release
                .assets
                .iter()
                .map(|asset| asset.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        })?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == wanted)
        .ok_or_else(|| SetupError::AssetNotFound {
            wanted: wanted.clone(),
            available: release
                .assets
                .iter()
                .map(|asset| asset.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        })?;
    tracing::info!(asset = %asset.name, version = %release.tag_name, "downloading lightpanda");
    let bytes = download_bytes(&asset.browser_download_url).await?;
    let target_dir = install_dir.join(&release.tag_name);
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|error| SetupError::Io(error.to_string()))?;
    let binary = lightpanda_binary(install_dir, &release.tag_name);
    tokio::fs::write(&binary, &bytes)
        .await
        .map_err(|error| SetupError::Io(error.to_string()))?;
    mark_executable(&binary)?;
    tracing::info!(binary = %binary.display(), "lightpanda installed");
    Ok(binary)
}

// ---------------------------------------------------------------------------
// Shared install helpers
// ---------------------------------------------------------------------------

/// Download a URL and sanity-check that it is a real artifact, not an error page.
#[cfg(feature = "download")]
async fn download_bytes(url: &str) -> Result<Vec<u8>, SetupError> {
    let response = reqwest::Client::new()
        .get(url)
        .header("User-Agent", "phoenix-browser")
        .send()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SetupError::Network(format!(
            "download returned {} for {url}",
            response.status()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))?
        .to_vec();
    if bytes.len() < 1024 * 1024 {
        // A real engine artifact is tens of megabytes; anything smaller is an
        // error page masquerading as a download.
        return Err(SetupError::Network(format!(
            "the download from {url} is suspiciously small ({} bytes)",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Make an installed binary executable on Unix (no-op on Windows).
#[cfg(feature = "download")]
fn mark_executable(binary: &Path) -> Result<(), SetupError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(binary, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| SetupError::Io(error.to_string()))?;
    }
    #[cfg(not(unix))]
    let _ = binary;
    Ok(())
}

/// Extract the named binary from a release archive (zip or tar.gz), or write
/// the bytes directly when the asset is a raw binary.
#[cfg(feature = "download")]
pub fn extract_named_binary(
    asset_name: &str,
    bytes: &[u8],
    target_dir: &Path,
    stem: &str,
) -> Result<PathBuf, SetupError> {
    if asset_name.ends_with(".zip") {
        extract_named_zip(bytes, target_dir, stem)
    } else if asset_name.ends_with(".tar.gz") {
        extract_named_tar_gz(bytes, target_dir, stem)
    } else {
        // Raw binary asset (Lightpanda publishes these).
        let binary = if cfg!(windows) {
            target_dir.join(format!("{stem}.exe"))
        } else {
            target_dir.join(stem)
        };
        std::fs::write(&binary, bytes).map_err(|error| SetupError::Io(error.to_string()))?;
        Ok(binary)
    }
}

#[cfg(feature = "download")]
fn extract_named_zip(bytes: &[u8], target_dir: &Path, stem: &str) -> Result<PathBuf, SetupError> {
    let wanted: Vec<String> = vec![stem.to_owned(), format!("{stem}.exe")];
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
        let name = entry.name().to_owned();
        let file_name = name.rsplit('/').next().unwrap_or(&name).to_owned();
        if !entry.is_file() || !wanted.contains(&file_name) {
            continue;
        }
        let target = target_dir.join(&file_name);
        let mut out =
            std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
        return Ok(target);
    }
    Err(SetupError::ArchiveLayout(format!(
        "the zip archive contained no {stem} binary"
    )))
}

/// Extract every entry of a Chrome-for-Testing-style zip, preserving the
/// archive's directory layout (`chrome-headless-shell-win64/...`). Paths are
/// sanitised against zip-slip.
#[cfg(feature = "download")]
pub fn extract_all_zip(bytes: &[u8], target_dir: &Path) -> Result<(), SetupError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
        let Some(enclosed) = entry.enclosed_name() else {
            // Absolute or traversing path: skip rather than write outside.
            continue;
        };
        let target = target_dir.join(enclosed);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| SetupError::Io(error.to_string()))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| SetupError::Io(error.to_string()))?;
        }
        let mut out =
            std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
    }
    Ok(())
}

#[cfg(feature = "download")]
fn extract_named_tar_gz(
    bytes: &[u8],
    target_dir: &Path,
    stem: &str,
) -> Result<PathBuf, SetupError> {
    let decoder = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|error| SetupError::ArchiveLayout(error.to_string()))?;
        let path = entry
            .path()
            .map_err(|error| SetupError::ArchiveLayout(error.to_string()))?
            .to_path_buf();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        if !entry.header().entry_type().is_file() || file_name != stem {
            continue;
        }
        let target = target_dir.join(&file_name);
        let mut out =
            std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
        return Ok(target);
    }
    Err(SetupError::ArchiveLayout(format!(
        "the tar archive contained no {stem} binary"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cft_manifest_parses_and_selects_the_platform() {
        let manifest: CfTManifest = serde_json::from_str(
            r#"{
                "timestamp": "2026-10-20T00:09:34.829Z",
                "channels": {
                    "Stable": {
                        "channel": "Stable",
                        "version": "156.0.8078.80",
                        "revision": "1706539",
                        "downloads": {
                            "chrome": [
                                {"platform": "win64", "url": "https://example/chrome-win64.zip"}
                            ],
                            "chrome-headless-shell": [
                                {"platform": "linux64", "url": "https://example/shell-linux64.zip"},
                                {"platform": "win64", "url": "https://example/shell-win64.zip"}
                            ]
                        }
                    }
                }
            }"#,
        )
        .unwrap();
        let channel = manifest.channels.get("Stable").unwrap();
        assert_eq!(channel.version, "156.0.8078.80");
        let entry = channel
            .downloads
            .get("chrome-headless-shell")
            .unwrap()
            .iter()
            .find(|download| download.platform == "win64")
            .unwrap();
        assert_eq!(entry.url, "https://example/shell-win64.zip");
    }

    #[test]
    fn cft_platform_keys_match_google_matrix() {
        let platform = Platform {
            arch: "x86_64",
            os: "windows",
            archive_extension: "zip",
        };
        assert_eq!(platform.cft_platform(), "win64");
        let mac_arm = Platform {
            arch: "aarch64",
            os: "macos",
            archive_extension: "tar.gz",
        };
        assert_eq!(mac_arm.cft_platform(), "mac-arm64");
        let mac_intel = Platform {
            arch: "x86_64",
            os: "macos",
            archive_extension: "tar.gz",
        };
        assert_eq!(mac_intel.cft_platform(), "mac-x64");
        let linux = Platform {
            arch: "x86_64",
            os: "linux",
            archive_extension: "tar.gz",
        };
        assert_eq!(linux.cft_platform(), "linux64");
    }

    #[test]
    fn lightpanda_assets_exist_off_windows_only() {
        let windows = Platform {
            arch: "x86_64",
            os: "windows",
            archive_extension: "zip",
        };
        assert_eq!(windows.lightpanda_asset_name(), None);
        let linux = Platform {
            arch: "x86_64",
            os: "linux",
            archive_extension: "tar.gz",
        };
        assert_eq!(
            linux.lightpanda_asset_name().as_deref(),
            Some("lightpanda-x86_64-linux")
        );
        let mac = Platform {
            arch: "aarch64",
            os: "macos",
            archive_extension: "tar.gz",
        };
        assert_eq!(
            mac.lightpanda_asset_name().as_deref(),
            Some("lightpanda-aarch64-macos")
        );
    }

    #[test]
    fn engine_install_dirs_are_per_engine_under_one_root() {
        // All engines share the root; obscura keeps its historical subdir so
        // existing installs keep resolving.
        assert!(default_install_dir().ends_with("obscura"));
        assert!(headless_shell_install_dir().ends_with("chrome-headless-shell"));
        assert!(lightpanda_install_dir().ends_with("lightpanda"));
    }

    #[test]
    fn asset_names_match_the_release_naming_scheme() {
        let platform = Platform {
            arch: "x86_64",
            os: "windows",
            archive_extension: "zip",
        };
        assert_eq!(
            platform.asset_name(ObscuraVariant::Full),
            "obscura-x86_64-windows.zip"
        );
        assert_eq!(
            platform.asset_name(ObscuraVariant::Stealth),
            "obscura-x86_64-windows-stealth.zip"
        );
        assert_eq!(
            platform.asset_name(ObscuraVariant::NoRender),
            "obscura-x86_64-windows-no-render.zip"
        );
        let mac = Platform {
            arch: "aarch64",
            os: "macos",
            archive_extension: "tar.gz",
        };
        assert_eq!(
            mac.asset_name(ObscuraVariant::NoRenderStealth),
            "obscura-aarch64-macos-no-render-stealth.tar.gz"
        );
        assert_eq!(
            mac.asset_name(ObscuraVariant::Full),
            "obscura-aarch64-macos.tar.gz"
        );
    }

    #[test]
    fn asset_selection_picks_the_exact_platform_file() {
        let release = Release {
            tag_name: "v0.2.5".into(),
            assets: vec![
                ReleaseAsset {
                    name: "obscura-aarch64-macos.tar.gz".into(),
                    browser_download_url: "u1".into(),
                    size: 1,
                },
                ReleaseAsset {
                    name: "obscura-x86_64-windows.zip".into(),
                    browser_download_url: "u2".into(),
                    size: 2,
                },
                ReleaseAsset {
                    name: "obscura-x86_64-windows-stealth.zip".into(),
                    browser_download_url: "u3".into(),
                    size: 3,
                },
            ],
        };
        let platform = Platform {
            arch: "x86_64",
            os: "windows",
            archive_extension: "zip",
        };
        let asset = select_asset(&release, &platform, ObscuraVariant::Full).unwrap();
        assert_eq!(asset.browser_download_url, "u2");
        let stealth = select_asset(&release, &platform, ObscuraVariant::Stealth).unwrap();
        assert_eq!(stealth.browser_download_url, "u3");
        // No aarch64-windows asset exists upstream: the error lists what does.
        let missing = Platform {
            arch: "aarch64",
            os: "windows",
            archive_extension: "zip",
        };
        let error = select_asset(&release, &missing, ObscuraVariant::Full).unwrap_err();
        assert!(error.to_string().contains("obscura-x86_64-windows.zip"));
    }

    #[test]
    fn install_paths_are_versioned() {
        let dir = Path::new("/data");
        assert_eq!(
            installed_binary(dir, "v0.2.5"),
            if cfg!(windows) {
                PathBuf::from("/data/v0.2.5/obscura.exe")
            } else {
                PathBuf::from("/data/v0.2.5/obscura")
            }
        );
    }
}
