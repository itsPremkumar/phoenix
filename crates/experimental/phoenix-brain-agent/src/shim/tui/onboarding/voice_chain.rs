pub fn promote_head(current: &[String], head: &str) -> Vec<String> {
    let mut chain: Vec<String> = vec![head.to_string()];
    for entry in current {
        if entry != head && !chain.contains(entry) {
            chain.push(entry.clone());
        }
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotes_head_and_dedups() {
        let current = vec!["a".into(), "b".into(), "c".into()];
        assert_eq!(promote_head(&current, "b"), vec!["b", "a", "c"]);
        assert_eq!(promote_head(&current, "z"), vec!["z", "a", "b", "c"]);
    }
}
