pub fn should_refresh_session_model(
    started_on_session_provider: bool,
    current_model: &str,
    reported_model: &str,
) -> bool {
    if !started_on_session_provider {
        return false;
    }
    if reported_model.trim().is_empty() {
        return false;
    }
    current_model != reported_model
}
