use crate::providers::merge_header_overrides;
use crate::types::Model;

pub(crate) fn build_base_headers(api_key: &str, model: &Model) -> Vec<(String, String)> {
    let mut headers = vec![("Authorization".to_string(), format!("Bearer {api_key}"))];
    merge_header_overrides(
        &mut headers,
        model
            .headers
            .iter()
            .flatten()
            .map(|(name, value)| (name.as_str(), value.as_str())),
    );
    headers
}
