// Shared bot-plugin router fixture for tests driving `phoenix_bot::create_bot_router`
// directly over an isolated database of the external SurrealDB test service.

pub struct Fixture {
    pub app: axum::Router,
    repositories: phoenix_storage_surrealdb::SurrealRepositories,
    database: String,
}

impl Fixture {
    pub async fn open() -> Result<Fixture, Box<dyn std::error::Error>> {
        let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()?;
        let database = surreal.database.clone();
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await?;
        let store = std::sync::Arc::new(
            phoenix_bot::SurrealBotStore::new(repositories.bots.clone())
                .with_config(repositories.bot_config.clone())
                .with_messages(repositories.agent_messages.clone()),
        );
        let app = phoenix_bot::create_bot_router(std::sync::Arc::new(
            phoenix_bot::BotService::new(store),
        ));
        Ok(Fixture {
            app,
            repositories,
            database,
        })
    }

    pub async fn cleanup(self) -> Result<(), Box<dyn std::error::Error>> {
        self.repositories
            .engine
            .remove_database(&self.database)
            .await?;
        Ok(())
    }
}

/// One human caller: an owning session principal.
pub fn caller(email: &str) -> phoenix_security::identity::Principal {
    let mut roles = std::collections::BTreeSet::new();
    roles.insert(phoenix_security::identity::Role::Owner);
    phoenix_security::identity::Principal::user(
        phoenix_security::identity::UserId::new(),
        email,
        roles,
    )
}

pub async fn request(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
    caller: Option<&phoenix_security::identity::Principal>,
) -> Result<axum::response::Response, Box<dyn std::error::Error>> {
    use tower::ServiceExt as _;

    let mut builder = axum::http::Request::builder().method(method).uri(path);
    if let Some(caller) = caller {
        builder = builder.extension(caller.clone());
    }
    let body = match body {
        Some(body) => {
            builder = builder.header(axum::http::header::CONTENT_TYPE, "application/json");
            axum::body::Body::from(body.to_string())
        }
        None => axum::body::Body::empty(),
    };
    Ok(app.clone().oneshot(builder.body(body)?).await?)
}
