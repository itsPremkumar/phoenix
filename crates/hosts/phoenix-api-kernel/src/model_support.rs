//! Cognitive-support helpers shared by the route families: the memory
//! plugin service accessor, the model conflict detector factory and the
//! consolidation service constructor. Canonical home is the kernel — both
//! former copies (phoenix-api-cognitive, phoenix-api-execution) were byte
//! -identical and only touch kernel-owned `AppState` seams.

use axum::http::StatusCode;
use axum::response::Response;

use crate::api_error_json as api_error;
use crate::AppState;

pub fn memory_plugin_service<T>(
    state: &AppState,
    plugin_id: &'static str,
    compatibility: impl FnOnce() -> T,
) -> Result<std::sync::Arc<T>, Response>
where
    T: phoenix_memory::MemoryServiceBinding,
{
    let prototype = if let Some(status) = state
        .plugin_statuses
        .iter()
        .find(|status| status.id == plugin_id)
    {
        if status.state != phoenix_plugins::PluginState::Active {
            return Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` is not active"),
            ));
        }
        state.tools.runtime_service::<T>().ok_or_else(|| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` did not publish its required service"),
            )
        })?
    } else if state.plugin_statuses.is_empty() {
        std::sync::Arc::new(compatibility())
    } else {
        return Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("memory plugin `{plugin_id}` is not part of the active composition"),
        ));
    };
    Ok(std::sync::Arc::new(
        prototype.bind_memory(state.memory.clone()),
    ))
}

pub fn model_detector(
    state: &AppState,
) -> Option<std::sync::Arc<phoenix_memory::ModelConflictDetector>> {
    let model = state.config.default_model.clone()?;
    Some(std::sync::Arc::new(
        phoenix_memory::ModelConflictDetector::new(
            std::sync::Arc::new(state.models.clone()),
            model,
        ),
    ))
}

pub fn consolidation_service(
    state: &AppState,
) -> Result<phoenix_memory::ConsolidationService, Response> {
    let service = memory_plugin_service(
        state,
        phoenix_memory::MemoryPlugin::CONSOLIDATION_PLUGIN,
        || phoenix_memory::ConsolidationService::new(state.memory.clone()),
    )?;
    let service = service
        .as_ref()
        .clone()
        .with_policy(phoenix_memory::ConsolidationPolicy {
            max_items_per_type: state.config.memory.max_items_per_type,
            ..phoenix_memory::ConsolidationPolicy::default()
        });
    if !state.config.memory.model_conflict_detection {
        return Ok(service);
    }
    match model_detector(state) {
        Some(detector) => Ok(service.with_detector(detector)),
        None => Ok(service),
    }
}
