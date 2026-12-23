//! Per-bot authored skill workspaces.
//!
//! The global catalogue ([`crate::default_skill_dirs`]) is shared by every
//! bot: `bot.skills` only selects from it. An authored workspace is a
//! separate root keyed by the bot id under the configured skills root, so a
//! skill written there is discovered for exactly one bot. The catalogue walk
//! reserves that `bots` directory and never descends into it, which keeps the
//! two sources separate: the catalogue is selection, the workspace is
//! authorship.
//!
//! Layout:
//!
//! ```text
//! <skills root>/bots/<bot-id>/<skill-name>/SKILL.md
//! <skills root>/bots/<bot-id>/.pending/<proposal-id>.json
//! <skills root>/bots/<bot-id>/.phoenix-skill-library.json
//! ```
//!
//! The state file is the [`SkillLibrary`] ledger: it records authored names
//! even after their `SKILL.md` disappears, which is how a missing authored
//! skill is reported as missing instead of silently vanishing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::library::{LibraryError, SkillLibrary};
use crate::trust::SkillTrustPolicy;
use crate::{discover_skills_in, default_skill_dirs, Skill, SkillError, SkillRoot, SkillSource};

/// Directory under a skills root holding one workspace per bot.
///
/// It is reserved: the catalogue walk never descends into it.
pub const BOT_SKILLS_DIR: &str = "bots";

/// Bound for a bot id used as a path component.
const MAX_BOT_ID_BYTES: usize = 128;

/// How an authored skill currently stands for its bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthoredSkillState {
    /// The manifest exists on disk and the bot may load it.
    Enabled,
    /// The manifest exists on disk but the bot's selection excludes it.
    Disabled,
    /// The bot's ledger records the skill but its manifest is not loadable
    /// (deleted, invalid, or unreadable). A missing skill is never enabled.
    Missing,
}

impl AuthoredSkillState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AuthoredSkillState::Enabled => "enabled",
            AuthoredSkillState::Disabled => "disabled",
            AuthoredSkillState::Missing => "missing",
        }
    }
}

/// One authored skill as reported to its owning bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthoredSkill {
    pub name: String,
    pub description: String,
    /// `None` when the manifest is missing on disk.
    pub path: Option<PathBuf>,
    pub state: AuthoredSkillState,
}

/// The authored skill workspace of exactly one bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotSkillWorkspace {
    root: PathBuf,
}

impl BotSkillWorkspace {
    /// Resolve the workspace for `bot_id`.
    ///
    /// `workspace_root` follows [`default_skill_dirs`] precedence: when a
    /// project root is configured the workspace lives under the project
    /// skills root (`<root>/.phoenix/skills/bots`); otherwise it lives under
    /// the user skills root (`<home>/skills/bots`).
    ///
    /// # Errors
    ///
    /// Returns an error when the bot id is not a safe path component or no
    /// skills root is configured.
    pub fn resolve(workspace_root: Option<&Path>, bot_id: &str) -> Result<Self, SkillError> {
        validate_bot_id(bot_id)?;
        let base = bot_skills_base(workspace_root).ok_or_else(|| {
            SkillError::InvalidBotId(format!(
                "no Phoenix data directory is configured for the bot workspace `{bot_id}`"
            ))
        })?;
        Ok(Self {
            root: base.join(bot_id),
        })
    }

    /// The directory that belongs to this bot alone.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The skill library over this workspace (the bot's own ledger, pending
    /// proposals and archive).
    #[must_use]
    pub fn library(&self) -> SkillLibrary {
        SkillLibrary::new(self.root.clone(), None)
    }

    /// Skills currently loadable from this workspace.
    #[must_use]
    pub fn discover(&self) -> Vec<Skill> {
        let roots = [SkillRoot {
            dir: self.root.clone(),
            source: SkillSource::User,
        }];
        discover_skills_in(&roots, &SkillTrustPolicy::standard())
    }

    /// The loadable skill named `name` (matched case-insensitively, like the
    /// bot's own allowlist).
    #[must_use]
    pub fn find(&self, name: &str) -> Option<Skill> {
        self.discover()
            .into_iter()
            .find(|skill| skill.name.eq_ignore_ascii_case(name))
    }

    /// Whether `name` is loadable from this bot's workspace right now.
    #[must_use]
    pub fn is_on_disk(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The canonical spelling of `name`: the loadable manifest's name when it
    /// exists, otherwise the ledger's recorded spelling. `None` means this
    /// workspace has never known the skill.
    ///
    /// # Errors
    ///
    /// Returns an error when the workspace ledger cannot be read.
    pub fn resolve_name(&self, name: &str) -> Result<Option<String>, LibraryError> {
        if let Some(skill) = self.find(name) {
            return Ok(Some(skill.name));
        }
        Ok(self
            .library()
            .recorded_names()?
            .into_iter()
            .find(|recorded| recorded.eq_ignore_ascii_case(name)))
    }

    /// Every authored skill of this bot with an honest state.
    ///
    /// `selected` is the bot's effective skill allowlist (`None` means the bot
    /// is unrestricted and may load every authored skill). A skill recorded in
    /// the ledger but not loadable from disk is always [`AuthoredSkillState::Missing`],
    /// whatever the selection says.
    ///
    /// # Errors
    ///
    /// Returns an error when the workspace ledger cannot be read.
    pub fn list_authored(
        &self,
        selected: Option<&[String]>,
    ) -> Result<Vec<AuthoredSkill>, LibraryError> {
        let recorded = self.library().recorded_names()?;
        let discovered = self.discover();
        let mut entries: Vec<AuthoredSkill> = Vec::new();
        let mut on_disk: BTreeSet<String> = BTreeSet::new();
        for skill in discovered {
            on_disk.insert(skill.name.to_ascii_lowercase());
            let selected = selected.is_none_or(|names| {
                names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&skill.name))
            });
            entries.push(AuthoredSkill {
                name: skill.name,
                description: skill.description,
                path: Some(skill.path),
                state: if selected {
                    AuthoredSkillState::Enabled
                } else {
                    AuthoredSkillState::Disabled
                },
            });
        }
        for name in recorded {
            if on_disk.contains(&name.to_ascii_lowercase()) {
                continue;
            }
            entries.push(AuthoredSkill {
                name,
                description: String::new(),
                path: None,
                state: AuthoredSkillState::Missing,
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    /// Stage a new authored skill as a pending proposal inside this bot's
    /// workspace. Nothing is loadable until the proposal is approved.
    ///
    /// # Errors
    ///
    /// Returns an error when the proposal cannot be staged.
    pub fn stage(
        &self,
        name: &str,
        content: &str,
        reason: &str,
    ) -> Result<crate::library::PendingSkillChange, LibraryError> {
        self.library().stage_create(name, content, false, reason)
    }

    /// Approve a staged proposal: the skill is written to this bot's
    /// workspace (still disabled until the bot's selection includes it).
    ///
    /// # Errors
    ///
    /// Returns an error when the proposal is unknown or cannot be approved.
    pub fn approve(
        &self,
        proposal_id: &str,
    ) -> Result<crate::library::ManagedSkill, LibraryError> {
        self.library().approve_pending(proposal_id)
    }

    /// Reject a staged proposal.
    ///
    /// # Errors
    ///
    /// Returns an error when the proposal is unknown or cannot be rejected.
    pub fn reject(&self, proposal_id: &str) -> Result<(), LibraryError> {
        self.library().reject_pending(proposal_id)
    }

    /// Archive an authored skill. Every skill under this root belongs to this
    /// bot, so the shared library's agent-managed gate does not apply; pinned
    /// skills are still refused.
    ///
    /// # Errors
    ///
    /// Returns an error when the skill is unknown, pinned or cannot be archived.
    pub fn archive(&self, name: &str) -> Result<String, LibraryError> {
        self.library().archive_owned(name)
    }
}

/// The root every bot workspace lives under.
///
/// It sits inside the configured skills root, but the catalogue walk reserves
/// [`BOT_SKILLS_DIR`] and never descends into it, so one bot's authored
/// skills cannot leak to every bot through the shared catalogue.
#[must_use]
pub fn bot_skills_base(workspace_root: Option<&Path>) -> Option<PathBuf> {
    match workspace_root {
        Some(root) => Some(
            root.join(".phoenix")
                .join("skills")
                .join(BOT_SKILLS_DIR),
        ),
        None => default_skill_dirs(None)
            .into_iter()
            .next()
            .map(|skills| skills.join(BOT_SKILLS_DIR)),
    }
}

fn validate_bot_id(bot_id: &str) -> Result<(), SkillError> {
    let valid = !bot_id.is_empty()
        && bot_id.len() <= MAX_BOT_ID_BYTES
        && !bot_id.starts_with('.')
        && bot_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if valid {
        return Ok(());
    }
    Err(SkillError::InvalidBotId(
        bot_id.chars().take(64).collect::<String>(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn workspace(root: &Path, bot: &str) -> BotSkillWorkspace {
        BotSkillWorkspace::resolve(Some(root), bot).expect("valid bot id")
    }

    fn skill(name: &str) -> String {
        format!("---\nname: {name}\ndescription: the {name} skill\n---\n\n# {name}\n")
    }

    #[test]
    fn a_bot_workspace_never_sees_another_bots_authored_skill() {
        let temp = TempDir::new().expect("temp dir");
        let alpha = workspace(temp.path(), "bot-alpha");
        let beta = workspace(temp.path(), "bot-beta");
        assert_ne!(alpha.root(), beta.root());

        alpha
            .library()
            .create("alpha-only", &skill("alpha-only"), false)
            .expect("author the skill");

        assert!(alpha.find("alpha-only").is_some());
        assert!(beta.find("alpha-only").is_none());
        assert_eq!(beta.list_authored(None).expect("list beta").len(), 0);
        // The workspace root sits under the global skills root but is
        // reserved, so the global walk never picks it up.
        let global = temp.path().join(".phoenix").join("skills");
        assert_eq!(crate::discover_skills(&[global]).len(), 0);
    }

    #[test]
    fn authored_workspaces_live_under_the_skills_root_and_never_leak_into_the_catalog() {
        let temp = TempDir::new().expect("temp dir");
        let skills_root = temp.path().join(".phoenix").join("skills");
        let alpha = workspace(temp.path(), "bot-alpha");
        let beta = workspace(temp.path(), "bot-beta");

        // The authored workspace is keyed by bot id under the configured skills root.
        assert_eq!(alpha.root(), skills_root.join("bots").join("bot-alpha"));
        assert_eq!(beta.root(), skills_root.join("bots").join("bot-beta"));

        alpha
            .library()
            .create("alpha-only", &skill("alpha-only"), false)
            .expect("author the skill");

        // The shared catalog is selection, not authorship: it must never
        // surface one bot's authored skill to every bot.
        let catalog = crate::discover_skills(std::slice::from_ref(&skills_root));
        assert!(catalog.iter().all(|entry| entry.name != "alpha-only"));
        assert!(beta.find("alpha-only").is_none());

        // A catalog skill stays in the catalog and is not authored by the bot.
        let shared = skills_root.join("shared");
        fs::create_dir_all(&shared).expect("shared dir");
        fs::write(shared.join("SKILL.md"), skill("shared")).expect("shared skill");
        assert!(crate::discover_skills(&[skills_root])
            .iter()
            .any(|entry| entry.name == "shared"));
        assert!(alpha.find("shared").is_none());
    }

    #[test]
    fn the_reserved_bots_name_is_refused_before_anything_is_written() {
        let temp = TempDir::new().expect("temp dir");
        let ws = workspace(temp.path(), "bot-alpha");

        // Decision: the reserved name is refused. `discover_skills` reserves
        // `bots` at the top of every skills root (the catalogue must never
        // descend into bot workspaces), so a skill with that name could never
        // be listed or loaded. Accepting the write and then failing to find
        // it in the listing would be the worst outcome.
        let created = ws
            .library()
            .create(BOT_SKILLS_DIR, &skill(BOT_SKILLS_DIR), false);
        let error = created.expect_err("creating the reserved name must be refused");
        assert!(matches!(&error, LibraryError::InvalidName), "{error}");

        // The refusal happens before the write: no half-written skill on disk
        // and no NotFound-after-write from the listing.
        assert!(!ws.root().join(BOT_SKILLS_DIR).exists());
        assert!(ws.library().list().expect("list").is_empty());

        // Staging is the other write path; it must refuse the same name and
        // leave no pending proposal behind.
        let staged = ws.stage(BOT_SKILLS_DIR, &skill(BOT_SKILLS_DIR), "reserved edge");
        let error = staged.expect_err("staging the reserved name must be refused");
        assert!(matches!(&error, LibraryError::InvalidName), "{error}");
        assert!(ws.library().pending().expect("pending").is_empty());
    }

    #[test]
    fn a_bot_id_cannot_escape_the_workspace_root() {
        let root = Path::new("C:/phoenix-state");
        for bad in ["", ".", "..", "../other", "a/b", "a\\b", ".hidden", "a b"] {
            assert!(
                BotSkillWorkspace::resolve(Some(root), bad).is_err(),
                "`{bad}` must be refused"
            );
        }
        let ok = BotSkillWorkspace::resolve(Some(root), "7f3c9a2e-1b4d-4c6f-9a0e-2d5b8c1e4f60")
            .expect("a uuid bot id is a safe path component");
        assert!(ok
            .root()
            .starts_with(root.join(".phoenix").join("skills").join(BOT_SKILLS_DIR)));
    }

    #[test]
    fn a_recorded_skill_missing_on_disk_is_missing_never_enabled() {
        let temp = TempDir::new().expect("temp dir");
        let ws = workspace(temp.path(), "bot-alpha");
        ws.library()
            .create("gone", &skill("gone"), false)
            .expect("author the skill");
        fs::remove_dir_all(ws.root().join("gone")).expect("lose the manifest");

        let selected = vec!["gone".to_string()];
        let listed = ws.list_authored(Some(&selected)).expect("list authored");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "gone");
        assert_eq!(listed[0].state, AuthoredSkillState::Missing);
        assert_eq!(listed[0].path, None);
        assert!(!ws.is_on_disk("gone"));
    }

    #[test]
    fn selection_decides_enabled_and_disabled_and_unrestricted_enables_all() {
        let temp = TempDir::new().expect("temp dir");
        let ws = workspace(temp.path(), "bot-alpha");
        for name in ["kept", "dropped"] {
            ws.library()
                .create(name, &skill(name), false)
                .expect("author the skill");
        }

        let selected = vec!["kept".to_string()];
        let listed = ws.list_authored(Some(&selected)).expect("list authored");
        let state = |name: &str| {
            listed
                .iter()
                .find(|entry| entry.name == name)
                .map(|entry| entry.state)
        };
        assert_eq!(state("kept"), Some(AuthoredSkillState::Enabled));
        assert_eq!(state("dropped"), Some(AuthoredSkillState::Disabled));

        let unrestricted = ws.list_authored(None).expect("list authored");
        assert!(unrestricted
            .iter()
            .all(|entry| entry.state == AuthoredSkillState::Enabled));
    }

    #[test]
    fn archiving_is_scoped_to_the_addressed_bot() {
        let temp = TempDir::new().expect("temp dir");
        let alpha = workspace(temp.path(), "bot-alpha");
        let beta = workspace(temp.path(), "bot-beta");
        for ws in [&alpha, &beta] {
            ws.library()
                .create("shared-name", &skill("shared-name"), false)
                .expect("author the skill");
        }

        let archived = alpha.archive("shared-name").expect("archive alpha's copy");

        assert_ne!(archived.len(), 0);
        assert!(alpha.find("shared-name").is_none());
        assert!(beta.find("shared-name").is_some());
    }

    #[test]
    fn a_pending_proposal_stays_in_its_bots_workspace_until_approved() {
        let temp = TempDir::new().expect("temp dir");
        let alpha = workspace(temp.path(), "bot-alpha");
        let beta = workspace(temp.path(), "bot-beta");

        let proposal = alpha
            .stage("drafted", &skill("drafted"), "the workshop proposed it")
            .expect("stage the proposal");

        assert!(alpha.find("drafted").is_none());
        assert_eq!(alpha.library().pending().expect("pending").len(), 1);
        assert!(beta.library().pending().expect("pending").is_empty());

        alpha.approve(&proposal.id).expect("approve the proposal");
        assert!(alpha.find("drafted").is_some());
        assert!(beta.find("drafted").is_none());
        assert!(alpha.library().pending().expect("pending").is_empty());
    }
}
