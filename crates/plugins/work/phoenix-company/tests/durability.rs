//! Durability: a fresh repository instance must rehydrate from the store.
//!
//! The embedded SurrealKV engine admits one process per directory, so a test
//! cannot reopen the same database inside one process. These tests instead build
//! a second repository over the same engine: its caches start empty, so anything
//! it returns can only have come from the key/value documents.

use phoenix_company::{CompanyPluginRepository, CompanySpec, SurrealCompanyStore};
use phoenix_storage_surrealdb::Store;

#[tokio::test]
async fn a_fresh_repository_rehydrates_companies() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("company.db");
    let store = Store::new(&path).unwrap();

    let writer = SurrealCompanyStore::new(store.clone());
    let mut company = CompanySpec::new("co-durable", "Durable Works", "software_agency");
    company.description = "created before the restart".into();
    writer.save_company(&company).await.unwrap();
    drop(writer);

    let reader = SurrealCompanyStore::new(store);
    let companies = reader.list_companies().await.unwrap();
    let found = companies
        .iter()
        .find(|entry| entry.company_id == "co-durable")
        .expect("the company is read back from the store");
    assert_eq!(found.description, "created before the restart");
}

#[tokio::test]
async fn deletion_is_persisted_too() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("company-delete.db");
    let store = Store::new(&path).unwrap();

    let writer = SurrealCompanyStore::new(store.clone());
    let company = CompanySpec::new("co-gone", "Gone Works", "software_agency");
    writer.save_company(&company).await.unwrap();
    assert!(writer.delete_company("co-gone").await.unwrap());
    drop(writer);

    let reader = SurrealCompanyStore::new(store);
    let companies = reader.list_companies().await.unwrap();
    assert!(!companies.iter().any(|entry| entry.company_id == "co-gone"));
}
