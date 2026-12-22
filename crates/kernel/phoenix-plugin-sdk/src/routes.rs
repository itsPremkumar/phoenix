use std::{
    any::{Any, TypeId},
    sync::Arc,
};

pub const ROUTES_REGISTER_PERMISSION: &str = "routes.register";

pub const PLUGIN_NAMESPACE_PREFIX: &str = "/api/plugins/";

#[derive(Clone)]
pub struct ApiRouteContribution {
    plugin_id: String,
    namespace: String,
    required: bool,
    router_type: TypeId,
    router: Arc<dyn Any + Send + Sync>,
}

impl std::fmt::Debug for ApiRouteContribution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiRouteContribution")
            .field("plugin_id", &self.plugin_id)
            .field("namespace", &self.namespace)
            .field("required", &self.required)
            .field("router_type", &self.router_type)
            .finish_non_exhaustive()
    }
}

impl ApiRouteContribution {
    /// # Errors
    ///
    /// Returns an error message when the plugin id or namespace is invalid.
    pub fn new<T: Any + Send + Sync>(
        plugin_id: impl Into<String>,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<Self, String> {
        Self::describe(plugin_id, namespace, router, false)
    }

    /// # Errors
    ///
    /// Returns an error message when the plugin id or namespace is invalid.
    pub fn new_required<T: Any + Send + Sync>(
        plugin_id: impl Into<String>,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<Self, String> {
        Self::describe(plugin_id, namespace, router, true)
    }

    pub(crate) fn describe<T: Any + Send + Sync>(
        plugin_id: impl Into<String>,
        namespace: impl Into<String>,
        router: T,
        required: bool,
    ) -> Result<Self, String> {
        let plugin_id = plugin_id.into();
        let namespace = namespace.into();
        if !crate::validation::is_valid_plugin_id(&plugin_id) {
            return Err(format!("invalid plugin API contribution id `{plugin_id}`"));
        }
        if !crate::validation::is_valid_plugin_namespace(&namespace) {
            return Err(format!("invalid plugin API namespace `{namespace}`"));
        }
        let bound = format!("{PLUGIN_NAMESPACE_PREFIX}{plugin_id}");
        let legacy_core_namespace = plugin_id
            .strip_suffix(".core")
            .is_some_and(|base| namespace == format!("{PLUGIN_NAMESPACE_PREFIX}{base}/v1"));
        if namespace != bound
            && !namespace.starts_with(&format!("{bound}/"))
            && !legacy_core_namespace
        {
            return Err(format!(
                "plugin `{plugin_id}` claims namespace `{namespace}` outside its own \
                 `/api/plugins/{plugin_id}/` surface"
            ));
        }
        Ok(Self {
            plugin_id,
            namespace,
            required,
            router_type: TypeId::of::<T>(),
            router: Arc::new(router),
        })
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    #[must_use]
    pub fn required(&self) -> bool {
        self.required
    }

    #[must_use]
    pub fn downcast_router<R: Any + Send + Sync>(&self) -> Option<Arc<R>> {
        if self.router_type != TypeId::of::<R>() {
            return None;
        }
        Arc::downcast::<R>(Arc::clone(&self.router)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contribution_carries_its_router_for_the_host_to_downcast() {
        let contribution = ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/phoenix.test.surface/v1",
            7u32,
        )
        .unwrap();
        assert_eq!(contribution.plugin_id(), "phoenix.test.surface");
        assert_eq!(
            contribution.namespace(),
            "/api/plugins/phoenix.test.surface/v1"
        );
        assert_eq!(*contribution.downcast_router::<u32>().unwrap(), 7);
        assert!(contribution.downcast_router::<u64>().is_none());
    }

    #[test]
    fn an_invalid_namespace_is_rejected_at_the_seam() {
        assert!(
            ApiRouteContribution::new("phoenix.test.surface", "/api/other/v1", ()).is_err(),
            "every plugin surface lives under /api/plugins/"
        );
        assert!(ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/../secrets/v1",
            ()
        )
        .is_err());
        assert!(ApiRouteContribution::new("Bad Id", "/api/plugins/ok/v1", ()).is_err());
    }

    #[test]
    fn a_namespace_is_bound_to_its_own_plugin_identity() {
        assert!(ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/phoenix.test.surface/v1",
            ()
        )
        .is_ok());
        assert!(ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/phoenix.test.surface",
            ()
        )
        .is_ok());
        assert!(ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/phoenix.other.surface/v1",
            ()
        )
        .is_err());
        assert!(ApiRouteContribution::new(
            "phoenix.test",
            "/api/plugins/phoenix.test.extension/v1",
            ()
        )
        .is_err());
    }

    #[test]
    fn a_core_plugin_may_keep_its_shorter_legacy_product_namespace() {
        let contribution = ApiRouteContribution::new_required(
            "phoenix.swarm.core",
            "/api/plugins/phoenix.swarm/v1",
            (),
        )
        .unwrap();
        assert_eq!(contribution.namespace(), "/api/plugins/phoenix.swarm/v1");
    }

    #[test]
    fn a_core_plugin_cannot_claim_an_unrelated_product_namespace() {
        assert!(ApiRouteContribution::new_required(
            "phoenix.swarm.core",
            "/api/plugins/phoenix.other/v1",
            (),
        )
        .is_err());
    }

    #[test]
    fn a_required_surface_is_distinguishable_from_an_optional_one() {
        let optional = ApiRouteContribution::new(
            "phoenix.test.surface",
            "/api/plugins/phoenix.test.surface/v1",
            (),
        )
        .unwrap();
        let required = ApiRouteContribution::new_required(
            "phoenix.test.surface",
            "/api/plugins/phoenix.test.surface/v1",
            (),
        )
        .unwrap();
        assert!(!optional.required());
        assert!(required.required());
    }
}
