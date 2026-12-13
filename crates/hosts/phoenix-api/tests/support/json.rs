// Response helper: reads the body and decodes it as JSON.

pub async fn json(response: axum::response::Response) -> serde_json::Value {
    serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("read body"),
    )
    .expect("JSON body")
}
