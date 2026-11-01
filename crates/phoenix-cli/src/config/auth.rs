//! `phoenix auth` — manage Phoenix accounts, sessions and personal access tokens.
//!
//! These commands use the configured identity repository, so accounts and credentials are
//! immediately available to the API and browser workspace regardless of the selected engine.

use std::sync::Arc;

use phoenix_config::{Config, DatabaseEngine};
use phoenix_storage_surrealdb::{IdentityRepository, Store};

use crate::cli::{AuthArgs, AuthSubcommand};

/// Run the requested authentication command.
pub async fn run(args: &AuthArgs) -> Result<i32, Box<dyn std::error::Error>> {
    let config = Config::load()?;
    let identity: Arc<dyn IdentityRepository> = match config.database.engine {
        DatabaseEngine::Sqlite => {
            crate::exec::ensure_sqlite_engine(&config)?;
            let database = std::path::PathBuf::from(&config.database.url);
            if let Some(parent) = database.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            Arc::new(Store::new(&database)?)
        }
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "cli-auth").await?;
            repositories.identity
        }
    };
    let auth = phoenix_api::auth::AuthService::with_repository(&config, identity.clone())?;

    match &args.command {
        AuthSubcommand::Status => {
            let needs_setup = auth.needs_setup().await?;
            let users = identity.list_users().await?;
            println!(
                "authentication: {}",
                if auth.is_enabled() {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            println!(
                "registration:   {}",
                if auth.allows_registration() {
                    "open"
                } else {
                    "closed"
                }
            );
            println!("accounts:       {}", users.len());
            if needs_setup {
                println!(
                    "setup:          required — run `phoenix auth init` to create the first account"
                );
            }
            for user in users {
                println!(
                    "  {}  {}  roles={}  status={}",
                    user.id,
                    user.email,
                    user.roles.join(","),
                    user.status
                );
            }
            Ok(0)
        }
        AuthSubcommand::Init => {
            if !auth.needs_setup().await? {
                return Err(
                    "setup has already been completed; use `phoenix auth token` to issue a token"
                        .into(),
                );
            }
            let email = require_value(args.email.clone(), "email", "email: ")?;
            let password = require_value(args.password.clone(), "password", "password: ")?;
            let id = auth
                .initialize(&email, &password, args.display_name.as_deref())
                .await?;
            println!("created owner account {id} ({email})");
            println!("any pre-existing resources are now owned by this account");
            Ok(0)
        }
        AuthSubcommand::Login => {
            let email = require_value(args.email.clone(), "email", "email: ")?;
            let password = require_value(args.password.clone(), "password", "password: ")?;
            let (token, user_id) = auth.login(&email, &password).await?;
            // The token is written to the credential store so the CLI and the server agree.
            crate::login::store_session(&email, &token)?;
            println!("signed in as {user_id} ({email})");
            Ok(0)
        }
        AuthSubcommand::Logout => {
            // The session is revoked server-side first, so the token is dead even if the local
            // copy survives.
            let revoked = match crate::login::load_session() {
                Ok(Some((_, token))) => auth.logout(&token).await.unwrap_or(false),
                _ => false,
            };
            crate::login::clear_session()?;
            println!(
                "signed out{}",
                if revoked {
                    " (the session was revoked)"
                } else {
                    ""
                }
            );
            Ok(0)
        }
        AuthSubcommand::Token(token_args) => {
            let who = require_session(identity.as_ref()).await?;
            let scopes = token_args
                .scope
                .iter()
                .map(|scope| scope.to_string())
                .collect::<Vec<_>>();
            let (token, id) = auth
                .create_personal_access_token(
                    &who,
                    token_args.name.as_deref().unwrap_or("phoenix-cli"),
                    &scopes,
                    token_args.expires_in_days,
                )
                .await?;
            println!("{token}");
            eprintln!("created personal access token {id}");
            Ok(0)
        }
        AuthSubcommand::Tokens => {
            let who = require_session(identity.as_ref()).await?;
            let tokens = identity.list_personal_access_tokens(who.id).await?;
            for token in tokens {
                println!(
                    "{}  {}  scopes={}  created={}  last_used={}",
                    token.id,
                    token.name,
                    if token.scopes.is_empty() {
                        "-".to_string()
                    } else {
                        token.scopes.join(",")
                    },
                    token.created_at,
                    token.last_used_at.unwrap_or_else(|| "-".to_string())
                );
            }
            Ok(0)
        }
        AuthSubcommand::Revoke(revoke_args) => {
            let who = require_session(identity.as_ref()).await?;
            let id = revoke_args
                .token_id
                .parse::<phoenix_identity::TokenId>()
                .map_err(|error| format!("invalid token identifier: {error}"))?;
            let revoked = identity.revoke_personal_access_token(id, who.id).await?;
            if revoked {
                println!("revoked {id}");
                Ok(0)
            } else {
                Err("token not found".into())
            }
        }
        AuthSubcommand::Whoami => {
            let who = require_session(identity.as_ref()).await?;
            println!("id:            {}", who.id);
            println!("email:         {}", who.email.unwrap_or_else(|| "-".into()));
            println!(
                "roles:         {}",
                who.roles
                    .iter()
                    .map(|role| role.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            Ok(0)
        }
    }
}

/// The principal behind the stored session, if there is one.
async fn require_session(
    identity: &dyn IdentityRepository,
) -> Result<phoenix_identity::Principal, Box<dyn std::error::Error>> {
    let Some((email, token)) = crate::login::load_session()? else {
        return Err("not signed in — run `phoenix auth login` first".into());
    };
    let hash = phoenix_identity::hash_token(&token);
    let session = identity
        .get_session_by_token_hash(&hash)
        .await?
        .ok_or("the stored session is no longer valid; run `phoenix auth login` again")?;
    if session.revoked_at.is_some() {
        return Err("the stored session was revoked; run `phoenix auth login` again".into());
    }
    let user = identity
        .get_user(session.user_id)
        .await?
        .ok_or("the stored session refers to an account that no longer exists")?;
    let _ = email;
    let roles = user
        .roles
        .iter()
        .filter_map(|role| role.parse::<phoenix_identity::Role>().ok())
        .collect();
    Ok(phoenix_identity::Principal {
        id: user.id,
        kind: phoenix_identity::PrincipalKind::Session,
        email: Some(user.email),
        display_name: user.display_name,
        roles,
        scopes: Default::default(),
        token_id: None,
    })
}

/// Read a value from the argument, the environment, or the terminal.
fn require_value(
    provided: Option<String>,
    name: &str,
    label: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(value) = provided.filter(|value| !value.trim().is_empty()) {
        return Ok(value);
    }
    if let Ok(value) = std::env::var(format!("PHOENIX_{}", name.to_uppercase())) {
        if !value.trim().is_empty() {
            return Ok(value);
        }
    }
    match prompt(label) {
        Some(value) => Ok(value),
        None => Err(format!("{name} is required; pass --{name} or type it at the prompt").into()),
    }
}

fn prompt(label: &str) -> Option<String> {
    use std::io::Write;
    print!("{label}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).ok()? == 0 {
        return None;
    }
    let trimmed = line.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}
