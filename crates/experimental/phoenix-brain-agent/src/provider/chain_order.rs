use std::sync::Arc;

use super::Provider;

pub(crate) fn widest_first(fallbacks: &[Arc<dyn Provider>]) -> Vec<Arc<dyn Provider>> {
    let mut ordered: Vec<Arc<dyn Provider>> = fallbacks.to_vec();
    ordered.sort_by_key(|fb| std::cmp::Reverse(window_of(fb.as_ref())));
    ordered
}

fn window_of(fb: &dyn Provider) -> Option<u32> {
    fb.context_window(fb.default_model())
}
