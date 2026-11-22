use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};

static ACTIVE_PROFILE: OnceLock<Option<String>> = OnceLock::new();

tokio::task_local! {
    static PROFILE_HOME_OVERRIDE: PathBuf;
    static PROFILE_NAME_OVERRIDE: String;
}

pub fn home_for_profile(name: Option<&str>) -> PathBuf {
    let base = base_opencrabs_dir();
    match name {
        None | Some("default") => base,
        Some(n) => base.join("profiles").join(n),
    }
}

pub async fn with_profile_home_async<F, T>(profile: Option<&str>, fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    let home = home_for_profile(profile);
    let name = profile.unwrap_or("default").to_string();
    PROFILE_NAME_OVERRIDE
        .scope(name, PROFILE_HOME_OVERRIDE.scope(home, fut))
        .await
}

pub fn current_profile_name() -> String {
    if let Ok(name) = PROFILE_NAME_OVERRIDE.try_with(|n| n.clone()) {
        return name;
    }
    active_profile().unwrap_or("default").to_string()
}

pub fn with_profile_home<T>(profile: Option<&str>, f: impl FnOnce() -> T) -> T {
    let home = home_for_profile(profile);
    let name = profile.unwrap_or("default").to_string();
    PROFILE_NAME_OVERRIDE.sync_scope(name, || PROFILE_HOME_OVERRIDE.sync_scope(home, f))
}

pub fn with_home_override<T>(home: PathBuf, f: impl FnOnce() -> T) -> T {
    PROFILE_HOME_OVERRIDE.sync_scope(home, f)
}

pub async fn with_home_override_async<T, F>(home: PathBuf, fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    PROFILE_HOME_OVERRIDE.scope(home, fut).await
}

pub fn set_active_profile(name: Option<String>) -> Result<()> {
    ACTIVE_PROFILE
        .set(name)
        .map_err(|_| anyhow::anyhow!("active profile already set"))
}

pub fn active_profile() -> Option<&'static str> {
    ACTIVE_PROFILE.get().and_then(|opt| opt.as_deref())
}

pub fn is_profile_set() -> bool {
    ACTIVE_PROFILE.get().is_some()
}

pub fn resolve_profile_home() -> PathBuf {
    if let Ok(home) = PROFILE_HOME_OVERRIDE.try_with(|h| h.clone()) {
        return home;
    }

    let base = base_opencrabs_dir();

    let profile_name = active_profile().map(String::from).or_else(|| {
        std::env::var("OPENCRABS_PROFILE")
            .ok()
            .filter(|s| !s.is_empty())
    });

    match profile_name.as_deref() {
        None | Some("default") => base,
        Some(name) => base.join("profiles").join(name),
    }
}

pub fn base_opencrabs_dir() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    home.join(".opencrabs")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileEntry {
    pub name: String,
    pub description: Option<String>,
    pub created_at: String,
    pub last_used: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileRegistry {
    #[serde(default)]
    pub profiles: HashMap<String, ProfileEntry>,
}

impl ProfileRegistry {
    fn path() -> PathBuf {
        base_opencrabs_dir().join("profiles.toml")
    }

    pub fn load() -> Result<Self> {
        let path = Self::path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let contents = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        toml::from_str(&contents).with_context(|| format!("failed to parse {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let contents = toml::to_string_pretty(self)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, &contents).with_context(|| format!("failed to write {}", tmp.display()))?;
        fs::rename(&tmp, &path)
            .with_context(|| format!("failed to rename {} -> {}", tmp.display(), path.display()))
    }

    pub fn modify<F>(f: F) -> Result<Self>
    where
        F: FnOnce(&mut Self),
    {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let lock_path = path.with_extension("toml.lock");
        let lock_file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .with_context(|| format!("failed to open lock {}", lock_path.display()))?;

        #[cfg(unix)]
        {
            use crate::shim::config::flock::{FlockOutcome, exclusive};
            use std::os::unix::io::AsRawFd;
            match exclusive(lock_file.as_raw_fd(), false) {
                FlockOutcome::Acquired => {}
                FlockOutcome::Held => {
                    bail!(
                        "failed to lock {}: held by another process",
                        lock_path.display()
                    )
                }
                FlockOutcome::Failed(e) => {
                    bail!("failed to lock {}: {}", lock_path.display(), e)
                }
            }
        }
        #[cfg(windows)]
        {
            use crate::shim::config::winlock::LockOutcome;
            use std::os::windows::io::AsRawHandle;
            match crate::config::winlock::exclusive(lock_file.as_raw_handle(), false) {
                LockOutcome::Acquired => {}
                LockOutcome::Held => {
                    bail!(
                        "failed to lock {}: held by another process",
                        lock_path.display()
                    )
                }
                LockOutcome::Failed(e) => {
                    bail!("failed to lock {}: {}", lock_path.display(), e)
                }
            }
        }

        let mut registry = Self::load()?;
        f(&mut registry);
        registry.save()?;

        let _ = lock_file;

        Ok(registry)
    }

    pub fn register(&mut self, name: &str, description: Option<&str>) {
        self.profiles.insert(
            name.to_string(),
            ProfileEntry {
                name: name.to_string(),
                description: description.map(String::from),
                created_at: Utc::now().to_rfc3339(),
                last_used: None,
            },
        );
    }

    pub fn touch(&mut self, name: &str) {
        if let Some(entry) = self.profiles.get_mut(name) {
            entry.last_used = Some(Utc::now().to_rfc3339());
        }
    }
}

pub fn create_profile(name: &str, description: Option<&str>) -> Result<PathBuf> {
    validate_profile_name(name)?;

    let profile_dir = base_opencrabs_dir().join("profiles").join(name);
    if profile_dir.exists() {
        bail!(
            "profile '{}' already exists at {}",
            name,
            profile_dir.display()
        );
    }

    fs::create_dir_all(&profile_dir)?;
    fs::create_dir_all(profile_dir.join("memory"))?;
    fs::create_dir_all(profile_dir.join("logs"))?;

    seed_brain_templates(&profile_dir);

    let name_owned = name.to_string();
    let desc_owned = description.map(|s| s.to_string());
    ProfileRegistry::modify(|reg| {
        reg.register(&name_owned, desc_owned.as_deref());
    })?;

    tracing::info!("Created profile '{}' at {}", name, profile_dir.display());
    Ok(profile_dir)
}

pub(crate) fn seed_brain_templates(profile_dir: &Path) {
    const TEMPLATES: &[(&str, &str)] = &[
        (
            "SOUL.md",
            include_str!("../../../../../../seed/brain-templates/shim/SOUL.md"),
        ),
        (
            "USER.md",
            include_str!("../../../../../../seed/brain-templates/shim/USER.md"),
        ),
        (
            "AGENTS.md",
            include_str!("../../../../../../seed/brain-templates/shim/AGENTS.md"),
        ),
        (
            "TOOLS.md",
            include_str!("../../../../../../seed/brain-templates/shim/TOOLS.md"),
        ),
        (
            "MEMORY.md",
            include_str!("../../../../../../seed/brain-templates/shim/MEMORY.md"),
        ),
        (
            "CODE.md",
            include_str!("../../../../../../seed/brain-templates/shim/CODE.md"),
        ),
        (
            "SECURITY.md",
            include_str!("../../../../../../seed/brain-templates/shim/SECURITY.md"),
        ),
        (
            "BOOT.md",
            include_str!("../../../../../../seed/brain-templates/shim/BOOT.md"),
        ),
        (
            "HEARTBEAT.md",
            include_str!("../../../../../../seed/brain-templates/shim/HEARTBEAT.md"),
        ),
    ];

    for (filename, content) in TEMPLATES {
        let target = profile_dir.join(filename);
        if target.exists() {
            continue;
        }
        if let Err(e) = fs::write(&target, content) {
            tracing::warn!(
                "create_profile: failed to seed {} in {}: {e}",
                filename,
                profile_dir.display(),
            );
        }
    }

    let safety_dir = profile_dir.join("safety");
    let verify_path = safety_dir.join("brain_verify.toml");
    if !verify_path.exists() {
        if let Err(e) = fs::create_dir_all(&safety_dir) {
            tracing::warn!(
                "seed_brain_templates: failed to create safety dir {}: {e}",
                safety_dir.display()
            );
        } else if let Err(e) = fs::write(
            &verify_path,
            include_str!("../../../../../../seed/brain-templates/shim/brain_verify.toml"),
        ) {
            tracing::warn!(
                "seed_brain_templates: failed to seed {}: {e}",
                verify_path.display()
            );
        }
    }

    let ralph_path = safety_dir.join("ralph_loop.toml");
    if !ralph_path.exists() {
        if let Err(e) = fs::create_dir_all(&safety_dir) {
            tracing::warn!(
                "seed_brain_templates: failed to create safety dir {}: {e}",
                safety_dir.display()
            );
        } else if let Err(e) = fs::write(
            &ralph_path,
            include_str!("../../../../../../seed/brain-templates/shim/ralph_loop.toml"),
        ) {
            tracing::warn!(
                "seed_brain_templates: failed to seed {}: {e}",
                ralph_path.display()
            );
        }
    }
}

pub fn ensure_brain_seeded() {
    let home = crate::config::opencrabs_home();
    seed_brain_templates(&home);
}

pub fn list_profiles() -> Result<Vec<ProfileEntry>> {
    let registry = ProfileRegistry::load()?;

    let mut profiles = vec![ProfileEntry {
        name: "default".to_string(),
        description: Some("Default profile (~/.opencrabs/)".to_string()),
        created_at: String::new(),
        last_used: None,
    }];

    let mut named: Vec<_> = registry.profiles.values().cloned().collect();
    named.sort_by(|a, b| a.name.cmp(&b.name));
    profiles.extend(named);

    Ok(profiles)
}

pub fn delete_profile(name: &str) -> Result<()> {
    if name == "default" {
        bail!("cannot delete the default profile");
    }

    let profile_dir = base_opencrabs_dir().join("profiles").join(name);
    if !profile_dir.exists() {
        bail!("profile '{}' does not exist", name);
    }

    fs::remove_dir_all(&profile_dir).with_context(|| {
        format!(
            "failed to delete profile directory: {}",
            profile_dir.display()
        )
    })?;

    let name_owned = name.to_string();
    ProfileRegistry::modify(|reg| {
        reg.profiles.remove(&name_owned);
    })?;

    tracing::info!("Deleted profile '{}'", name);
    Ok(())
}

pub fn export_profile(name: &str, output: &Path) -> Result<()> {
    let profile_dir = if name == "default" {
        base_opencrabs_dir()
    } else {
        let dir = base_opencrabs_dir().join("profiles").join(name);
        if !dir.exists() {
            bail!("profile '{}' does not exist", name);
        }
        dir
    };

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tar::Builder;

    let file = fs::File::create(output)
        .with_context(|| format!("failed to create {}", output.display()))?;
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar = Builder::new(enc);

    tar.append_dir_all(name, &profile_dir)
        .with_context(|| "failed to add profile to archive")?;

    tar.finish()?;
    tracing::info!("Exported profile '{}' to {}", name, output.display());
    Ok(())
}

pub fn import_profile(archive: &Path) -> Result<String> {
    use flate2::read::GzDecoder;
    use tar::Archive;

    if !archive.exists() {
        bail!("archive not found: {}", archive.display());
    }

    let file = fs::File::open(archive)?;
    let dec = GzDecoder::new(file);
    let mut ar = Archive::new(dec);

    let profile_name = {
        let file = fs::File::open(archive)?;
        let dec = GzDecoder::new(file);
        let mut ar = Archive::new(dec);
        let first = ar.entries()?.next();
        match first {
            Some(Ok(entry)) => {
                let path = entry.path()?;
                path.components()
                    .next()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .unwrap_or_default()
            }
            _ => bail!("archive is empty"),
        }
    };

    if profile_name.is_empty() {
        bail!("could not determine profile name from archive");
    }

    let target = base_opencrabs_dir().join("profiles");
    fs::create_dir_all(&target)?;

    ar.unpack(&target)
        .with_context(|| "failed to extract archive")?;

    let pname = profile_name.clone();
    ProfileRegistry::modify(|reg| {
        if !reg.profiles.contains_key(&pname) {
            reg.register(&pname, Some("Imported profile"));
        }
    })?;

    tracing::info!(
        "Imported profile '{}' from {}",
        profile_name,
        archive.display()
    );
    Ok(profile_name)
}

pub fn migrate_profile(from: &str, to: &str, force: bool) -> Result<Vec<String>> {
    let base = base_opencrabs_dir();

    let src_dir = if from == "default" {
        base.clone()
    } else {
        let dir = base.join("profiles").join(from);
        if !dir.exists() {
            bail!("source profile '{}' does not exist", from);
        }
        dir
    };

    let dst_dir = if to == "default" {
        base.clone()
    } else {
        let dir = base.join("profiles").join(to);
        if !dir.exists() {
            bail!(
                "destination profile '{}' does not exist. Create it first with: opencrabs profile create {}",
                to,
                to
            );
        }
        dir
    };

    if src_dir == dst_dir {
        bail!("source and destination profiles are the same");
    }

    let mut migrated = Vec::new();

    let skip_files = ["profiles.toml", "layout.json"];

    for entry in fs::read_dir(&src_dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        if path.is_file() {
            let dominated = name_str.ends_with(".md") || name_str.ends_with(".toml");
            if !dominated || skip_files.contains(&name_str.as_ref()) {
                continue;
            }

            let dst_path = dst_dir.join(&name);
            if dst_path.exists() && !force {
                tracing::warn!(
                    "Skipping '{}' — already exists in '{}' (use --force to overwrite)",
                    name_str,
                    to
                );
                continue;
            }

            fs::copy(&path, &dst_path).with_context(|| {
                format!(
                    "failed to copy {} to {}",
                    path.display(),
                    dst_path.display()
                )
            })?;
            migrated.push(name_str.to_string());
        }
    }

    let src_memory = src_dir.join("memory");
    if src_memory.exists() && src_memory.is_dir() {
        let dst_memory = dst_dir.join("memory");
        fs::create_dir_all(&dst_memory)?;

        for entry in fs::read_dir(&src_memory)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                let dst_path = dst_memory.join(&name);

                if dst_path.exists() && !force {
                    tracing::warn!(
                        "Skipping memory/'{}' — already exists (use --force to overwrite)",
                        name_str
                    );
                    continue;
                }

                fs::copy(&path, &dst_path)?;
                migrated.push(format!("memory/{}", name_str));
            }
        }
    }

    tracing::info!(
        "Migrated {} files from profile '{}' to '{}'",
        migrated.len(),
        from,
        to
    );
    Ok(migrated)
}

pub(crate) fn parse_lock_owner_pid(field: &str) -> Option<u32> {
    let field = field.trim();
    let head = match field.split_once(':') {
        Some((head, _)) => head,
        None => field,
    };
    head.trim().parse::<u32>().ok().filter(|&p| p != 0)
}

pub(crate) fn split_pid_ticks(field: &str) -> Option<(u32, Option<u64>)> {
    let (pid_field, ticks_field) = match field.trim().split_once(':') {
        Some((p, t)) => (p, Some(t)),
        None => (field, None),
    };
    let pid = parse_lock_owner_pid(pid_field)?;
    let ticks = ticks_field.and_then(|t| t.trim().parse::<u64>().ok());
    Some((pid, ticks))
}

pub(crate) fn owner_stamp() -> String {
    let pid = std::process::id();
    match own_creation_stamp() {
        Some(ticks) => format!("{pid}:{ticks}"),
        None => pid.to_string(),
    }
}

#[cfg(windows)]
fn own_creation_stamp() -> Option<u64> {
    crate::config::winlock::own_creation_ticks()
}

#[cfg(target_os = "linux")]
fn own_creation_stamp() -> Option<u64> {
    proc_stat_starttime(std::process::id())
}

#[cfg(target_os = "macos")]
fn own_creation_stamp() -> Option<u64> {
    macos_process_start_epoch(std::process::id())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn own_creation_stamp() -> Option<u64> {
    None
}

#[cfg(windows)]
pub(crate) fn process_creation_stamp(pid: u32) -> Option<u64> {
    crate::config::winlock::creation_ticks_of(pid)
}

#[cfg(target_os = "linux")]
pub(crate) fn process_creation_stamp(pid: u32) -> Option<u64> {
    proc_stat_starttime(pid)
}

#[cfg(target_os = "macos")]
pub(crate) fn process_creation_stamp(pid: u32) -> Option<u64> {
    macos_process_start_epoch(pid)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn process_creation_stamp(_pid: u32) -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn proc_stat_starttime(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(19)?.parse::<u64>().ok()
}

#[cfg(target_os = "macos")]
fn macos_process_start_epoch(pid: u32) -> Option<u64> {
    let mut info: libc::proc_bsdinfo = unsafe { core::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            std::ptr::addr_of_mut!(info).cast(),
            size,
        )
    };
    (got == size).then_some(info.pbi_start_tvsec)
}

#[cfg(target_os = "linux")]
pub(crate) fn boot_epoch() -> Option<i64> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    stat.lines()
        .find_map(|l| l.strip_prefix("btime "))
        .and_then(|v| v.trim().parse::<i64>().ok())
}

#[cfg(target_os = "macos")]
pub(crate) fn boot_epoch() -> Option<i64> {
    let mut mib = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    let mut tv: libc::timeval = unsafe { core::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::timeval>() as libc::size_t;
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::addr_of_mut!(tv).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(tv.tv_sec as i64)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn boot_epoch() -> Option<i64> {
    None
}

pub(crate) fn stamp_owner_is_live(pid_field: &str, lock_file: &Path) -> bool {
    let Some((pid, ticks)) = split_pid_ticks(pid_field) else {
        return false;
    };
    if !is_pid_alive(pid) {
        return false;
    }
    if let Some(recorded) = ticks
        && let Some(live) = process_creation_stamp(pid)
        && live != recorded
    {
        return false;
    }
    if let Some(boot) = boot_epoch()
        && let Ok(written) = fs::metadata(lock_file).and_then(|m| m.modified())
    {
        let written = written
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(i64::MAX);
        if written < boot {
            return false;
        }
    }
    true
}

pub fn acquire_token_lock(channel: &str, token_hash: &str) -> Result<()> {
    let lock_dir = base_opencrabs_dir().join("locks");
    fs::create_dir_all(&lock_dir)?;

    let lock_file = lock_dir.join(format!("{}_{}.lock", channel, token_hash));
    let current_profile = active_profile().unwrap_or("default");
    let pid = std::process::id();

    if lock_file.exists() {
        let contents = fs::read_to_string(&lock_file).unwrap_or_default();
        let parts: Vec<&str> = contents.splitn(2, ':').collect();
        if parts.len() == 2 {
            let locked_profile = parts[0];
            match parse_lock_owner_pid(parts[1]) {
                None => {
                    tracing::warn!(
                        "lock file {} has an invalid owner PID ({:?}) — treating as stale and taking over",
                        lock_file.display(),
                        parts[1]
                    );
                }
                Some(locked_pid) => {
                    let owner_is_live = stamp_owner_is_live(parts[1], &lock_file);
                    if locked_profile == current_profile {
                        if owner_is_live && locked_pid != pid {
                            bail!(
                                "profile '{}' already running (PID {}). Only one instance per profile allowed.",
                                current_profile,
                                locked_pid
                            );
                        }
                    } else if owner_is_live {
                        bail!(
                            "channel '{}' token is locked by profile '{}' (PID {}). \
                             Two profiles cannot share the same bot credential.",
                            channel,
                            locked_profile,
                            locked_pid
                        );
                    }
                }
            }
        }
    }

    fs::write(&lock_file, format!("{}:{}", current_profile, owner_stamp()))?;
    Ok(())
}

pub fn release_token_lock(channel: &str, token_hash: &str) {
    let lock_file = base_opencrabs_dir()
        .join("locks")
        .join(format!("{}_{}.lock", channel, token_hash));
    let _ = fs::remove_file(lock_file);
}

pub fn release_all_locks() {
    let lock_dir = base_opencrabs_dir().join("locks");
    let current_profile = active_profile().unwrap_or("default");
    let expected = format!("{}:{}", current_profile, owner_stamp());

    if let Ok(entries) = fs::read_dir(&lock_dir) {
        for entry in entries.flatten() {
            if let Ok(contents) = fs::read_to_string(entry.path())
                && contents.trim() == expected
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn hash_token(token: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    token.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub struct SchedulerLock {
    _file: fs::File,
}

pub fn acquire_scheduler_lock(profile: &str) -> Option<SchedulerLock> {
    acquire_scheduler_lock_in(
        &base_opencrabs_dir().join("locks").join("scheduler"),
        profile,
    )
}

pub(crate) fn acquire_scheduler_lock_in(lock_dir: &Path, profile: &str) -> Option<SchedulerLock> {
    if let Err(e) = fs::create_dir_all(lock_dir) {
        tracing::warn!(
            "scheduler lock: cannot create {}: {e} — not spawning scheduler",
            lock_dir.display()
        );
        return None;
    }
    let path = lock_dir.join(format!("{profile}.lock"));
    let file = match fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(
                "scheduler lock: cannot open {}: {e} — not spawning scheduler",
                path.display()
            );
            return None;
        }
    };

    #[cfg(unix)]
    {
        use crate::shim::config::flock::{FlockOutcome, exclusive};
        use std::os::unix::io::AsRawFd;
        match exclusive(file.as_raw_fd(), true) {
            FlockOutcome::Acquired => {}
            FlockOutcome::Held => return None,
            FlockOutcome::Failed(e) => {
                tracing::warn!(
                    "scheduler lock: cannot lock {}: {e} - not spawning scheduler",
                    path.display()
                );
                return None;
            }
        }
    }

    #[cfg(windows)]
    {
        use crate::shim::config::winlock::LockOutcome;
        use std::os::windows::io::AsRawHandle;
        match crate::config::winlock::exclusive(file.as_raw_handle(), true) {
            LockOutcome::Acquired => {}
            LockOutcome::Held => return None,
            LockOutcome::Failed(e) => {
                tracing::warn!(
                    "scheduler lock: cannot lock {}: {e} - not spawning scheduler",
                    path.display()
                );
                return None;
            }
        }
    }

    {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = &file;
        let _ = f.set_len(0);
        let _ = f.seek(SeekFrom::Start(0));
        if let Err(e) = write!(f, "{}", owner_stamp()) {
            tracing::debug!("scheduler lock: could not stamp PID into {path:?}: {e}");
        }
    }

    Some(SchedulerLock { _file: file })
}

pub struct InstanceLock {
    _file: fs::File,
}

pub enum InstanceGuard {
    Acquired(InstanceLock),
    Held { pid: Option<u32> },
    Unavailable,
}

pub fn acquire_instance_lock(profile: &str) -> InstanceGuard {
    acquire_instance_lock_in(
        &base_opencrabs_dir().join("locks").join("instance"),
        profile,
    )
}

pub fn instance_running(profile: &str) -> bool {
    instance_running_in(
        &base_opencrabs_dir().join("locks").join("instance"),
        profile,
    )
}

pub(crate) fn instance_running_in(lock_dir: &Path, profile: &str) -> bool {
    let path = lock_dir.join(format!("{profile}.lock"));
    match fs::read_to_string(&path) {
        Ok(contents) => stamp_owner_is_live(contents.trim(), &path),
        Err(_) => false,
    }
}

pub(crate) fn acquire_instance_lock_in(lock_dir: &Path, profile: &str) -> InstanceGuard {
    if let Err(e) = fs::create_dir_all(lock_dir) {
        tracing::warn!(
            "instance lock: cannot create {}: {e} — starting without the guard",
            lock_dir.display()
        );
        return InstanceGuard::Unavailable;
    }
    let path = lock_dir.join(format!("{profile}.lock"));
    let file = match fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(
                "instance lock: cannot open {}: {e} — starting without the guard",
                path.display()
            );
            return InstanceGuard::Unavailable;
        }
    };

    #[cfg(unix)]
    {
        use crate::shim::config::flock::{FlockOutcome, exclusive};
        use std::os::unix::io::AsRawFd;
        match exclusive(file.as_raw_fd(), true) {
            FlockOutcome::Acquired => {}
            FlockOutcome::Failed(e) => {
                tracing::warn!(
                    "instance lock: cannot lock {}: {e} - starting without the guard",
                    path.display()
                );
                return InstanceGuard::Unavailable;
            }
            FlockOutcome::Held => {
                let pid = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| split_pid_ticks(&s).map(|(pid, _)| pid))
                    .filter(|p| is_pid_alive(*p));
                return InstanceGuard::Held { pid };
            }
        }
    }

    #[cfg(windows)]
    {
        use crate::shim::config::winlock::LockOutcome;
        use std::os::windows::io::AsRawHandle;
        match crate::config::winlock::exclusive(file.as_raw_handle(), true) {
            LockOutcome::Acquired => {}
            LockOutcome::Held => {
                let pid = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| split_pid_ticks(&s).map(|(pid, _)| pid))
                    .filter(|p| is_pid_alive(*p));
                return InstanceGuard::Held { pid };
            }
            LockOutcome::Failed(e) => {
                tracing::warn!(
                    "instance lock: cannot lock {}: {e} - starting without the guard",
                    path.display()
                );
                return InstanceGuard::Unavailable;
            }
        }
    }

    {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = &file;
        let _ = f.set_len(0);
        let _ = f.seek(SeekFrom::Start(0));
        if let Err(e) = write!(f, "{}", owner_stamp()) {
            tracing::debug!("instance lock: could not stamp PID into {path:?}: {e}");
        }
    }

    InstanceGuard::Acquired(InstanceLock { _file: file })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreemptedInstance {
    pub pid: u32,
    pub channels: Vec<String>,
    pub stopped: bool,
}

#[derive(Default)]
pub(crate) struct ForeignOwner {
    pub(crate) creation_ticks: Option<u64>,
    pub(crate) channels: Vec<String>,
}

fn newest_ticks(current: Option<u64>, candidate: Option<u64>) -> Option<u64> {
    current.max(candidate)
}

pub(crate) fn resolve_creation_ticks(live: Option<u64>, claims: &[Option<u64>]) -> Option<u64> {
    match live {
        Some(live) => claims.contains(&Some(live)).then_some(live),
        None => claims.iter().copied().fold(None, newest_ticks),
    }
}

pub(crate) fn foreign_lock_owners(
    lock_dir: &Path,
) -> std::collections::BTreeMap<u32, ForeignOwner> {
    let current_profile = active_profile().unwrap_or("default");
    let self_pid = std::process::id();
    let mut owners: std::collections::BTreeMap<u32, ForeignOwner> = Default::default();
    let mut claims: std::collections::BTreeMap<u32, Vec<Option<u64>>> = Default::default();

    let entries = match fs::read_dir(lock_dir) {
        Ok(e) => e,
        Err(_) => return owners,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let fname = match path.file_name().and_then(|n| n.to_str()) {
            Some(f) if f.ends_with(".lock") => f.to_string(),
            _ => continue,
        };
        let contents = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let (profile, pid_field) = match contents.trim().split_once(':') {
            Some(p) => p,
            None => continue,
        };
        if profile != current_profile {
            continue;
        }
        let (pid, ticks) = match split_pid_ticks(pid_field) {
            Some(pair) => pair,
            None => continue,
        };
        if pid == self_pid || !stamp_owner_is_live(pid_field, &path) {
            continue;
        }
        let channel = fname
            .strip_suffix(".lock")
            .and_then(|s| s.rsplit_once('_'))
            .map(|(c, _)| c.to_string())
            .unwrap_or(fname);
        let owner = owners.entry(pid).or_default();
        owner.channels.push(channel);
        claims.entry(pid).or_default().push(ticks);
    }
    for (pid, owner) in owners.iter_mut() {
        if let Some(claims) = claims.get(pid) {
            owner.creation_ticks = resolve_creation_ticks(process_creation_stamp(*pid), claims);
        }
    }
    owners
}

pub fn preempt_other_profile_instances() -> Vec<PreemptedInstance> {
    preempt_instances_in(&base_opencrabs_dir().join("locks"), true)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn parse_launchctl_labels(output: &str) -> Vec<String> {
    const PREFIX: &str = "com.opencrabs.";
    let mut labels = Vec::new();
    for line in output.lines() {
        let Some(label) = line.rsplit('\t').next() else {
            continue;
        };
        if label.starts_with(PREFIX) && !labels.iter().any(|l: &String| l == label) {
            labels.push(label.to_string());
        }
    }
    labels
}

pub(crate) fn preempt_instances_in(lock_dir: &Path, stop_services: bool) -> Vec<PreemptedInstance> {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut owners = foreign_lock_owners(lock_dir);

    #[cfg(windows)]
    {
        if owners.is_empty() {
            let profile = active_profile().unwrap_or("default");
            let ipath = lock_dir.join("instance").join(format!("{profile}.lock"));
            if let Ok(contents) = fs::read_to_string(&ipath) {
                if let Some((pid, ticks)) = split_pid_ticks(&contents) {
                    if pid != std::process::id() && is_pid_alive(pid) {
                        match crate::config::winlock::terminate(pid, ticks) {
                            Ok(()) => {
                                owners.insert(
                                    pid,
                                    ForeignOwner {
                                        creation_ticks: ticks,
                                        channels: vec!["instance".to_string()],
                                    },
                                );
                            }
                            Err(e) => {
                                tracing::debug!(
                                    pid,
                                    error = %e,
                                    "preempt: instance-lock owner rejected by fail-closed verify"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    if owners.is_empty() {
        return Vec::new();
    }

    #[cfg(target_os = "macos")]
    if stop_services {
        match std::process::Command::new("launchctl").arg("list").output() {
            Ok(out) => {
                let labels = parse_launchctl_labels(&String::from_utf8_lossy(&out.stdout));
                let uid = unsafe { libc::getuid() };
                for label in labels {
                    tracing::info!(label = %label, "preempt: bootouting launchd agent");
                    let res = std::process::Command::new("launchctl")
                        .arg("bootout")
                        .arg(format!("gui/{uid}/{label}"))
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                    if let Err(e) = res {
                        tracing::debug!(label = %label, error = %e, "preempt: launchctl bootout spawn failed");
                    }
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "preempt: launchctl list spawn failed");
            }
        }
    }

    if stop_services {
        for user in [false, true] {
            let mut cmd = std::process::Command::new("systemctl");
            if user {
                cmd.arg("--user");
            }
            cmd.arg("stop")
                .arg("opencrabs*.service")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            if let Err(e) = cmd.status() {
                tracing::debug!(user, error = %e, "preempt: systemctl stop spawn failed (likely no systemd)");
            }
        }
    }

    #[cfg(unix)]
    for &pid in owners.keys() {
        let ret = unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            tracing::debug!(pid, error = %err, "preempt: SIGTERM to background instance failed");
        }
    }

    #[cfg(windows)]
    {
        for (pid, owner) in owners.iter() {
            if let Err(e) = crate::config::winlock::terminate(*pid, owner.creation_ticks) {
                tracing::debug!(pid, error = %e, "preempt: TerminateProcess refused or failed");
            }
        }
    }

    let mut results: Vec<PreemptedInstance> = owners
        .into_iter()
        .map(|(pid, owner)| {
            let mut channels = owner.channels;
            channels.sort();
            channels.dedup();
            PreemptedInstance {
                pid,
                channels,
                stopped: false,
            }
        })
        .collect();

    for _ in 0..30 {
        if results.iter().all(|r| !is_pid_alive(r.pid)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    #[cfg(unix)]
    {
        let stragglers: Vec<u32> = results
            .iter()
            .filter(|r| is_pid_alive(r.pid))
            .map(|r| r.pid)
            .collect();
        if !stragglers.is_empty() {
            for pid in &stragglers {
                let ret = unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
                if ret != 0 {
                    let err = std::io::Error::last_os_error();
                    tracing::warn!(pid = *pid, error = %err, "preempt: SIGKILL to stubborn instance failed");
                }
            }
            for _ in 0..10 {
                if stragglers.iter().all(|p| !is_pid_alive(*p)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }

    for r in &mut results {
        r.stopped = !is_pid_alive(r.pid);
        if r.stopped {
            tracing::info!(
                pid = r.pid,
                channels = ?r.channels,
                "TUI priority: stopped background instance that held channel locks"
            );
        } else {
            tracing::warn!(
                pid = r.pid,
                channels = ?r.channels,
                "TUI priority: background instance still alive after stop request — its channel locks may still contend"
            );
        }
    }
    results
}

pub fn validate_profile_name(name: &str) -> Result<()> {
    if name == "default" {
        bail!("'default' is reserved — the default profile is ~/.opencrabs/");
    }
    if name.is_empty() || name.len() > 64 {
        bail!("profile name must be 1-64 characters");
    }
    if let Some((pos, c)) = name
        .chars()
        .enumerate()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '-' || *c == '_'))
    {
        bail!(
            "profile name can only contain alphanumeric, hyphens, and underscores \
             (rejected {:?} U+{:04X} at position {})",
            c,
            c as u32,
            pos
        );
    }
    Ok(())
}

pub(crate) fn is_pid_alive(pid: u32) -> bool {
    let Ok(signed_pid) = i32::try_from(pid) else {
        return false;
    };
    if signed_pid <= 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let ret = unsafe { libc::kill(signed_pid, 0) };
        if ret == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
            fn CloseHandle(hObject: isize) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle == 0 {
            false
        } else {
            unsafe { CloseHandle(handle) };
            true
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}
