use phoenix_storage::{CompanyDoc, CompanyOsRepository, CompanyTickRecord};
use phoenix_storage_surrealdb::{SurrealCompanyOsRepository, SurrealEngine};

#[tokio::test]
async fn company_documents_and_append_only_ticks_use_owner_scoped_surreal_records() {
    let engine = SurrealEngine::open_in_memory()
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
    assert!(
        repository
            .get_company_doc("owner-b", &company.company_id)
            .await
            .expect("owner isolation check")
            .is_none()
    );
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
    assert!(
        repository
            .list_company_ticks("owner-b", &company.company_id, 20)
            .await
            .expect("tick owner isolation")
            .is_empty()
    );
}
