

/// Delete a session.
async fn delete_session(Path(session_id): Path<String>, State(state): State<AppState>) -> Response {
    let mut plane = PLANE.lock().unwrap();
    plane.delete_session(&session_id);
    // Also delete from SurrealDB for durability
    let _ = state
        .surreal()
        .query("DELETE \$id WHERE id = \$session_id;"
        .bind((\"session_id\", value(surrealdb::types::RecordId::new("
            \"session\",
            &session_id
        ))))
        .await
        .map_err(|error| crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()));
    Json(json!({ \"data\": { \"deleted\": true } })).into_response()
}
