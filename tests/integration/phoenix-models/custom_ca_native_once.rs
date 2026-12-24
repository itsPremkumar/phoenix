#![cfg(all(target_family = "unix", not(target_vendor = "apple")))]

mod common;

#[tokio::test]
async fn the_native_trust_store_is_read_once_per_process() {
    let mut server = common::tls_catalog_server(2).await;
    let ca_env = common::ca_bundle_env("SSL_CERT_FILE", &server.ca_pem);

    let fetcher = phoenix_models::model_catalog::fetch::CatalogFetcher::new();
    let phoenix_models::model_catalog::fetch::FetchOutcome::Fresh { body, .. } = fetcher
        .fetch(&format!("{}/x", server.base_url), None)
        .await
        .expect("catalog fetch")
    else {
        panic!("expected a fresh body");
    };
    assert_eq!(body, common::TLS_TEST_BODY.as_bytes());

    ca_env.delete_bundle();
    let client = phoenix_agent_ai::utils::tls::http_client_builder()
        .expect("TLS client builder")
        .build()
        .expect("plain client");
    let response = client
        .get(format!("{}/y", server.base_url))
        .send()
        .await
        .expect("plain client GET after the bundle is gone");
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(
        response.text().await.expect("plain client body"),
        common::TLS_TEST_BODY
    );

    (&mut server.task).await.expect("catalog fixture completed");
}
