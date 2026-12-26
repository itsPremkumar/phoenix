use phoenix_storage_surrealdb::companies::CompanyFigureRow;
use phoenix_storage_surrealdb::{
    runtime::SurrealRepositories, SurrealCompanyOsRepository, SurrealEngine,
};
use phoenix_storage_surrealdb::{CompanyDoc, CompanyOsRepository, CompanyTickRecord};

#[tokio::test]
async fn company_documents_and_append_only_ticks_use_owner_scoped_surreal_records() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("schema applies");
    let repository = SurrealCompanyOsRepository::new(engine);
    let mut company = CompanyDoc::default_company();
    company.owner_id = "owner-a".into();
    company.name = "Phoenix Test Company".into();
    repository
        .save_company_doc(&company)
        .await
        .expect("company document persists");

    let loaded = repository
        .get_company_doc("owner-a", &company.company_id)
        .await
        .expect("company document reads")
        .expect("company exists");
    assert_eq!(loaded, company);
    assert!(repository
        .get_company_doc("owner-b", &company.company_id)
        .await
        .expect("owner isolation check")
        .is_none());
    assert_eq!(
        repository
            .list_company_ids("owner-a")
            .await
            .expect("owner list"),
        vec![company.company_id.clone()]
    );

    let tick = CompanyTickRecord {
        company_id: company.company_id.clone(),
        reason: "verified test tick".into(),
        ..CompanyTickRecord::default()
    };
    repository
        .append_company_tick("owner-a", &tick)
        .await
        .expect("tick appends");
    repository
        .append_company_tick("owner-a", &tick)
        .await
        .expect("identical retry is idempotent");
    let ticks = repository
        .list_company_ticks("owner-a", &company.company_id, 20)
        .await
        .expect("tick ledger reads");
    assert_eq!(ticks, vec![tick]);
    assert!(repository
        .list_company_ticks("owner-b", &company.company_id, 20)
        .await
        .expect("tick owner isolation")
        .is_empty());
}

#[tokio::test]
async fn company_bot_hiring_and_retirement_use_the_owner_scoped_surreal_repository() {
    let repositories = SurrealRepositories::open_isolated("company-owner")
        .await
        .expect("Surreal schema applies");
    let bot = repositories
        .bots
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "company-worker",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "company_os_test",
        })
        .await
        .expect("bot is created in SurrealDB");

    let archived = repositories
        .bots
        .archive_bot(&bot.id, "company staffing test", "company_os_test")
        .await
        .expect("bot retirement is persisted in SurrealDB");
    assert_eq!(archived.state, "archived");

    let events = repositories
        .bots
        .bot_events(&bot.id, 10)
        .await
        .expect("workforce audit events are readable");
    assert!(events.iter().any(|event| event.kind == "bot.archived"));
}

#[tokio::test]
async fn company_figures_are_append_only_and_owner_scoped_in_surrealdb() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("schema applies");
    let repository = SurrealCompanyOsRepository::new(engine);
    let mut company = CompanyDoc::default_company();
    company.owner_id = "figure-owner".into();
    repository
        .save_company_doc(&company)
        .await
        .expect("company document persists");
    let figure = CompanyFigureRow {
        id: "figure-1".into(),
        company_id: company.company_id.clone(),
        metric: "revenue".into(),
        basis: "actual".into(),
        value: 125,
        unit: "USD".into(),
        recorded_by: "operator".into(),
        recorded_at: "2026-10-28T10:00:00Z".into(),
    };
    repository
        .append_company_figure("figure-owner", &figure)
        .await
        .expect("figure is written to SurrealDB");
    repository
        .append_company_figure("figure-owner", &figure)
        .await
        .expect("identical retry is idempotent");

    assert_eq!(
        repository
            .list_company_figures("figure-owner", &company.company_id, Some("actual"), 10)
            .await
            .expect("figure list reads")
            .as_slice(),
        std::slice::from_ref(&figure)
    );
    assert!(repository
        .list_company_figures("other-owner", &company.company_id, None, 10)
        .await
        .expect("owner scope is applied")
        .is_empty());
    assert!(repository
        .list_company_figures("figure-owner", &company.company_id, Some("budgeted"), 10)
        .await
        .expect("basis filter is applied")
        .is_empty());
}
