// Keep the historical public path while sharing one implementation with the
// extracted integrations crate.
pub use phoenix_superagent_integrations::integrations::ids::{effect_key, key, receipt_key};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reexport_wires_canonical_id_helpers() {
        let id = key(&["trigger", "github", "issue:42", "comment:1"]);
        assert_eq!(id.len(), 32);
        assert!(id
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));

        let effect = effect_key("reply", "msg:1");
        let receipt = receipt_key("feishu", "reply", "msg:1");
        assert_ne!(effect, receipt);
        assert_eq!(effect, effect_key("reply", "msg:1"));
        assert_eq!(receipt, receipt_key("feishu", "reply", "msg:1"));
    }
}
