pub fn is_owner(allowed: &[String], bot_owner: &[String], user_id: &str) -> bool {
    if allowed.is_empty() && bot_owner.is_empty() {
        return false;
    }
    let user_id = user_id.trim_start_matches('+');
    if !bot_owner.is_empty() {
        bot_owner
            .iter()
            .any(|o| o.trim_start_matches('+') == user_id)
    } else {
        allowed
            .first()
            .is_some_and(|o| o.trim_start_matches('+') == user_id)
    }
}

pub fn seed_bot_owner(allowed: &[String], bot_owner: &[String]) -> Option<Vec<String>> {
    if !bot_owner.is_empty() {
        return None;
    }
    allowed.first().map(|o| vec![o.clone()])
}
