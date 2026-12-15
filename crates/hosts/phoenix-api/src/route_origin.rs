//! Registration-origin and collision bookkeeping for the API router assembly.
//!
//! Axum does not expose the routes a [`Router`] holds, so the assembly records
//! what it mounts: every merged host family and every plugin contribution.
//! Nested namespaces are checked before nesting, which keeps the diagnosis
//! (both origins) available where axum would otherwise panic on the
//! overlapping route. Method+path registrations share the same table so a
//! future per-route registration site gets collision reporting for free.
//!
//! Test routers (for example the `GET /api/live` duplicates in `frontend.rs`
//! tests) can record themselves as [`RouteOrigin::TestHarness`]; those
//! registrations are reported but never counted as production collisions.

use std::collections::BTreeMap;
use std::fmt;

use axum::Router;
use serde::{Serialize, Serializer};
use serde_json::{json, Value};

/// Source of a mounted route family or a single route registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteOrigin {
    /// Mounted directly by the host router chain in `lib.rs`.
    HostDirect,
    /// Mounted from a lifecycle-registered plugin contribution.
    Plugin {
        /// Plugin that contributed the surface.
        plugin_id: String,
    },
    /// Mounted by a test router; never counted as a production collision.
    TestHarness,
}

impl RouteOrigin {
    /// Whether this origin belongs to a test router rather than production.
    #[must_use]
    pub fn is_test_only(&self) -> bool {
        matches!(self, Self::TestHarness)
    }
}

impl fmt::Display for RouteOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostDirect => formatter.write_str("host direct chain"),
            Self::Plugin { plugin_id } => write!(formatter, "plugin `{plugin_id}`"),
            Self::TestHarness => formatter.write_str("test harness"),
        }
    }
}

impl Serialize for RouteOrigin {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// One route family mounted during assembly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MountedFamily {
    /// Family name (module name for host groups, plugin id for contributions).
    pub family: String,
    /// Mount point: `/` for a root merge, the nested prefix for a plugin.
    pub namespace: String,
    /// Where the family came from.
    pub origin: RouteOrigin,
}

/// A duplicate registration between two origins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteCollision {
    /// HTTP method, or `NEST` for a nested namespace registration.
    pub method: String,
    /// Registered path (the namespace for a `NEST` registration).
    pub path: String,
    /// Origin that registered the path first.
    pub first: RouteOrigin,
    /// Origin that registered the path again.
    pub second: RouteOrigin,
    /// Whether both origins belong to the production assembly.
    pub production: bool,
}

/// Assembly-time record of mounted families and duplicate registrations.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RouteAssemblyReport {
    families: Vec<MountedFamily>,
    #[serde(skip)]
    registrations: BTreeMap<(String, String), RouteOrigin>,
    collisions: Vec<RouteCollision>,
}

impl RouteAssemblyReport {
    /// Empty report.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a host family and hand its router back for the merge chain.
    pub fn mount_host_family<S>(&mut self, family: &str, router: Router<S>) -> Router<S> {
        self.mount_family(family, "/", RouteOrigin::HostDirect);
        router
    }

    /// Record a mounted family.
    pub fn mount_family(&mut self, family: &str, namespace: &str, origin: RouteOrigin) {
        self.families.push(MountedFamily {
            family: family.to_string(),
            namespace: namespace.to_string(),
            origin,
        });
    }

    /// Record a nested namespace and report whether it is unique.
    ///
    /// Returns `false` when an existing contribution already owns the
    /// namespace (or a parent/child of it); the caller must not mount the
    /// duplicate, and the collision is recorded with both origins.
    pub fn register_namespace(&mut self, namespace: &str, origin: RouteOrigin) -> bool {
        let overlapping = self
            .registrations
            .iter()
            .find(|((method, path), _)| method == "NEST" && namespaces_overlap(path, namespace))
            .map(|(_, existing)| existing.clone());
        if let Some(existing) = overlapping {
            self.record_collision("NEST", namespace, existing, origin);
            return false;
        }
        self.registrations
            .insert(("NEST".to_string(), namespace.to_string()), origin);
        true
    }

    /// Record a method+path registration and report whether it is unique.
    ///
    /// Returns `false` when the method+path is already registered; the
    /// collision is recorded with both origins.
    pub fn register_route(&mut self, method: &str, path: &str, origin: RouteOrigin) -> bool {
        let key = (method.to_ascii_uppercase(), path.to_string());
        if let Some(existing) = self.registrations.get(&key).cloned() {
            self.record_collision(&key.0, &key.1, existing, origin);
            return false;
        }
        self.registrations.insert(key, origin);
        true
    }

    /// Every collision recorded during assembly.
    #[must_use]
    pub fn collisions(&self) -> &[RouteCollision] {
        &self.collisions
    }

    /// Collisions with two production origins; test-only duplicates do not count.
    #[must_use]
    pub fn production_collision_count(&self) -> usize {
        self.collisions
            .iter()
            .filter(|collision| collision.production)
            .count()
    }

    /// Human-readable production collisions for a health message.
    #[must_use]
    pub fn collision_summary(&self) -> String {
        self.collisions
            .iter()
            .filter(|collision| collision.production)
            .map(|collision| {
                format!(
                    "{} {} ({} vs {})",
                    collision.method, collision.path, collision.first, collision.second
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Additive payload for the API status surface.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let host_direct = self
            .families
            .iter()
            .filter(|family| family.origin == RouteOrigin::HostDirect)
            .count();
        let plugin = self
            .families
            .iter()
            .filter(|family| matches!(family.origin, RouteOrigin::Plugin { .. }))
            .count();
        let test_harness = self
            .families
            .iter()
            .filter(|family| family.origin == RouteOrigin::TestHarness)
            .count();
        json!({
            "available": true,
            "families": self.families,
            "family_count": self.families.len(),
            "origin_counts": {
                "host_direct": host_direct,
                "plugin": plugin,
                "test_harness": test_harness,
            },
            "recorded_registrations": self.registrations.len(),
            "collisions": self.collisions,
            "production_collision_count": self.production_collision_count(),
        })
    }

    fn record_collision(
        &mut self,
        method: &str,
        path: &str,
        first: RouteOrigin,
        second: RouteOrigin,
    ) {
        let production = !first.is_test_only() && !second.is_test_only();
        tracing::error!(
            method = %method,
            path = %path,
            first_origin = %first,
            second_origin = %second,
            production,
            "duplicate route registration detected while assembling the API router"
        );
        self.collisions.push(RouteCollision {
            method: method.to_string(),
            path: path.to_string(),
            first,
            second,
            production,
        });
    }
}

/// Whether two nested namespaces are equal or one contains the other.
fn namespaces_overlap(left: &str, right: &str) -> bool {
    left == right
        || left.starts_with(&format!("{right}/"))
        || right.starts_with(&format!("{left}/"))
}

#[cfg(test)]
mod tests {
    use super::{namespaces_overlap, RouteAssemblyReport, RouteOrigin};

    #[test]
    fn namespaces_overlap_only_on_equal_or_nested_prefixes() {
        assert!(namespaces_overlap("/api/plugins/a/v1", "/api/plugins/a/v1"));
        assert!(namespaces_overlap(
            "/api/plugins/a/v1",
            "/api/plugins/a/v1/admin"
        ));
        assert!(namespaces_overlap(
            "/api/plugins/a/v1/admin",
            "/api/plugins/a/v1"
        ));
        assert!(!namespaces_overlap(
            "/api/plugins/a/v1",
            "/api/plugins/a/v2"
        ));
        assert!(!namespaces_overlap(
            "/api/plugins/a/v1",
            "/api/plugins/ab/v1"
        ));
    }

    #[test]
    fn a_production_duplicate_is_reported_with_both_origins() {
        let mut report = RouteAssemblyReport::new();
        assert!(report.register_route("GET", "/api/live", RouteOrigin::HostDirect));
        assert!(!report.register_route(
            "GET",
            "/api/live",
            RouteOrigin::Plugin {
                plugin_id: "phoenix.swarm.core".into(),
            },
        ));
        assert_eq!(report.production_collision_count(), 1);
        let collision = &report.collisions()[0];
        assert_eq!(collision.method, "GET");
        assert_eq!(collision.path, "/api/live");
        assert_eq!(collision.first, RouteOrigin::HostDirect);
        assert_eq!(
            collision.second,
            RouteOrigin::Plugin {
                plugin_id: "phoenix.swarm.core".into()
            }
        );
        assert!(report.collision_summary().contains("phoenix.swarm.core"));
    }

    #[test]
    fn a_test_only_duplicate_is_reported_but_not_counted_as_production() {
        // Mirrors the known `GET /api/live` duplicate in the frontend test
        // routers: it is a real duplicate in source but not a production
        // collision, so it must not degrade API health.
        let mut report = RouteAssemblyReport::new();
        assert!(report.register_route("GET", "/api/live", RouteOrigin::TestHarness));
        assert!(!report.register_route("GET", "/api/live", RouteOrigin::TestHarness));
        assert_eq!(report.collisions().len(), 1);
        assert_eq!(report.production_collision_count(), 0);
        assert!(report.collision_summary().is_empty());
    }

    #[test]
    fn a_duplicate_namespace_is_rejected_and_reported() {
        let mut report = RouteAssemblyReport::new();
        let first = RouteOrigin::Plugin {
            plugin_id: "phoenix.test.first".into(),
        };
        let second = RouteOrigin::Plugin {
            plugin_id: "phoenix.test.second".into(),
        };
        assert!(report.register_namespace("/api/plugins/phoenix.test.shared/v1", first));
        assert!(!report.register_namespace("/api/plugins/phoenix.test.shared/v1", second));
        assert!(!report.register_namespace(
            "/api/plugins/phoenix.test.shared/v1/child",
            RouteOrigin::Plugin {
                plugin_id: "phoenix.test.third".into(),
            }
        ));
        assert_eq!(report.production_collision_count(), 2);
        let payload = report.to_json();
        assert_eq!(payload["production_collision_count"], 2);
        assert_eq!(payload["collisions"][0]["method"], "NEST");
        assert!(payload["collisions"][0]["first"]
            .as_str()
            .unwrap()
            .contains("phoenix.test.first"));
        assert!(payload["collisions"][0]["second"]
            .as_str()
            .unwrap()
            .contains("phoenix.test.second"));
    }

    #[test]
    fn the_payload_summarizes_origins_additively() {
        let mut report = RouteAssemblyReport::new();
        report.mount_family("core", "/", RouteOrigin::HostDirect);
        report.mount_family(
            "phoenix.test.plugin",
            "/api/plugins/phoenix.test.plugin/v1",
            RouteOrigin::Plugin {
                plugin_id: "phoenix.test.plugin".into(),
            },
        );
        let payload = report.to_json();
        assert_eq!(payload["available"], true);
        assert_eq!(payload["family_count"], 2);
        assert_eq!(payload["origin_counts"]["host_direct"], 1);
        assert_eq!(payload["origin_counts"]["plugin"], 1);
        assert_eq!(payload["origin_counts"]["test_harness"], 0);
        assert_eq!(payload["production_collision_count"], 0);
    }
}
