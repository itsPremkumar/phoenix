//! The `api.routes` seam: plugin-owned API route contributions.
//!
//! A plugin that serves an HTTP surface declares it through its manifest (`routes.register`)
//! and contributes one named route surface during activation. The host mounts every
//! contribution behind its shared auth, CSRF, request-bounds and loopback policy, so a
//! contribution can never bypass the API host's transport rules.
//!
//! The router travels type-erased: this module stays free of HTTP framework types, and the
//! API host downcasts to the router type its composition expects. A contribution whose router
//! does not match the host's expected type fails loudly at mount time rather than silently
//! disappearing.

use std::{
    any::{Any, TypeId},
    sync::Arc,
};

/// The permission a plugin declares in its manifest to mount one API route surface.
pub const ROUTES_REGISTER_PERMISSION: &str = "routes.register";

/// The well-known namespace prefix every plugin route surface is mounted under.
pub const PLUGIN_NAMESPACE_PREFIX: &str = "/api/plugins/";

/// One named API route surface a plugin contributes to the host during activation.
#[derive(Clone)]
pub struct ApiRouteContribution {
    plugin_id: String,
    namespace: String,
    required: bool,
    router_type: TypeId,
    router: Arc<dyn Any + Send + Sync>,
}

impl ApiRouteContribution {
    /// Describe one optional route surface owned by `plugin_id` and mounted under `namespace`.
    ///
    /// The plugin identity and namespace are validated here, at the seam's definition owner,
    /// so an invalid contribution fails the plugin's activation instead of surfacing as an
    /// unclear mount error in the API host. The router's concrete type is fixed from the
    /// contributed value itself, exactly like a typed service registration.
    ///
    /// A namespace is bound to its plugin: it must be `/api/plugins/{plugin_id}` or live
    /// below it, so a contribution can never claim another plugin's surface.
    pub fn new<T: Any + Send + Sync>(
        plugin_id: impl Into<String>,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<Self, String> {
        Self::describe(plugin_id, namespace, router, false)
    }

    /// Describe one required route surface: the composition declared this surface part of
    /// what the plugin is for, so the host must abort startup — with rollback — when the
    /// surface cannot be mounted, instead of reporting the plugin healthy without it.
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
        let bound = format!("{}{}", PLUGIN_NAMESPACE_PREFIX, plugin_id);
        // Core plugins keep the shorter product namespace used before the
        // `.core` identity suffix was introduced (for example,
        // `phoenix.swarm.core` owns `/api/plugins/phoenix.swarm/v1`). This
        // exception only removes that terminal suffix; arbitrary cross-plugin
        // route claims remain rejected.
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

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Whether the composition treats this surface as part of the plugin's required shape.
    pub fn required(&self) -> bool {
        self.required
    }

    /// The concrete router this contribution carries, when it matches the host's expected type.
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
        // A host expecting a different router type fails loudly instead of mounting nothing.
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
        // The plugin's own surface, with or without versioned suffixes, is fine.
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
        // Another plugin's namespace — even a prefix-neighbour — is rejected.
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
