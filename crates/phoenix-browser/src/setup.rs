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

/// Fetch the release metadata for a tag (`"latest"` resolves the newest release).
pub async fn fetch_release(version: &str) -> Result<Release, SetupError> {
    let url = match version {
        "latest" => format!("https://api.github.com/repos/{OBSCURA_REPO}/releases/latest"),
        tag => format!("https://api.github.com/repos/{OBSCURA_REPO}/releases/tags/{tag}"),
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

/// The directory Obscura is installed into:
/// `%LOCALAPPDATA%\phoenix\browsers\obscura` on Windows,
/// `~/.local/share/phoenix/browsers/obscura` elsewhere
/// (honouring `XDG_DATA_HOME`). An explicit `install_dir` overrides all of it.
pub fn default_install_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("PHOENIX_BROWSER_INSTALL_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("phoenix").join("browsers").join("obscura");
        }
    }
    let data_home = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .ok()
        .or_else(|| std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    data_home.join("phoenix").join("browsers").join("obscura")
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

    let client = reqwest::Client::new();
    let response = client
        .get(&asset.browser_download_url)
        .header("User-Agent", "phoenix-browser")
        .send()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SetupError::Network(format!(
            "asset download returned {}",
            response.status()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| SetupError::Network(error.to_string()))?;
    if bytes.len() < 1024 * 1024 {
        // A real release asset is tens of megabytes; anything smaller is an
        // error page masquerading as an archive.
        return Err(SetupError::Network(format!(
            "asset '{}' is suspiciously small ({} bytes)",
            asset.name,
            bytes.len()
        )));
    }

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
pub fn extract_binary(asset_name: &str, bytes: &[u8], target_dir: &Path) -> Result<PathBuf, SetupError> {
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
        let mut out = std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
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
        let mut out = std::fs::File::create(&target).map_err(|error| SetupError::Io(error.to_string()))?;
        std::io::copy(&mut entry, &mut out).map_err(|error| SetupError::Io(error.to_string()))?;
        return Ok(target);
    }
    Err(SetupError::ArchiveLayout(
        "the tar archive contained no obscura binary".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_names_match_the_release_naming_scheme() {
        let platform = Platform { arch: "x86_64", os: "windows", archive_extension: "zip" };
        assert_eq!(platform.asset_name(ObscuraVariant::Full), "obscura-x86_64-windows.zip");
        assert_eq!(
            platform.asset_name(ObscuraVariant::Stealth),
            "obscura-x86_64-windows-stealth.zip"
        );
        assert_eq!(
            platform.asset_name(ObscuraVariant::NoRender),
            "obscura-x86_64-windows-no-render.zip"
        );
        let mac = Platform { arch: "aarch64", os: "macos", archive_extension: "tar.gz" };
        assert_eq!(
            mac.asset_name(ObscuraVariant::NoRenderStealth),
            "obscura-aarch64-macos-no-render-stealth.tar.gz"
        );
        assert_eq!(mac.asset_name(ObscuraVariant::Full), "obscura-aarch64-macos.tar.gz");
    }

    #[test]
    fn asset_selection_picks_the_exact_platform_file() {
        let release = Release {
            tag_name: "v0.2.5".into(),
            assets: vec![
                ReleaseAsset { name: "obscura-aarch64-macos.tar.gz".into(), browser_download_url: "u1".into(), size: 1 },
                ReleaseAsset { name: "obscura-x86_64-windows.zip".into(), browser_download_url: "u2".into(), size: 2 },
                ReleaseAsset { name: "obscura-x86_64-windows-stealth.zip".into(), browser_download_url: "u3".into(), size: 3 },
            ],
        };
        let platform = Platform { arch: "x86_64", os: "windows", archive_extension: "zip" };
        let asset = select_asset(&release, &platform, ObscuraVariant::Full).unwrap();
        assert_eq!(asset.browser_download_url, "u2");
        let stealth = select_asset(&release, &platform, ObscuraVariant::Stealth).unwrap();
        assert_eq!(stealth.browser_download_url, "u3");
        // No aarch64-windows asset exists upstream: the error lists what does.
        let missing = Platform { arch: "aarch64", os: "windows", archive_extension: "zip" };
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
