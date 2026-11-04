//! Roles, resources and the fail-closed authorization policy.
//!
//! The policy is compiled from configuration. An unknown role, resource or action is a
//! *configuration error*, not a silent allow: `RbacPolicy::from_grants` fails loudly, and
//! `RbacPolicy::allows` returns `false` for any principal that carries no matching grant.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::identity::principal::Principal;

/// A protected resource family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Threads,
    Messages,
    Runs,
    Goals,
    Tasks,
    Bots,
    Swarms,
    Subagents,
    Groups,
    Memories,
    Approvals,
    Skills,
    Plugins,
    Models,
    Providers,
    Projects,
    Workflows,
    Channels,
    Mcp,
    Users,
    Tokens,
    Settings,
    System,
}

impl Resource {
    /// All resources, used to grant a role full access.
    pub const ALL: &'static [Resource] = &[
        Resource::Threads,
        Resource::Messages,
        Resource::Runs,
        Resource::Goals,
        Resource::Tasks,
        Resource::Bots,
        Resource::Swarms,
        Resource::Subagents,
        Resource::Groups,
        Resource::Memories,
        Resource::Approvals,
        Resource::Skills,
        Resource::Plugins,
        Resource::Models,
        Resource::Providers,
        Resource::Projects,
        Resource::Workflows,
        Resource::Channels,
        Resource::Mcp,
        Resource::Users,
        Resource::Tokens,
        Resource::Settings,
        Resource::System,
    ];

    /// Stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Resource::Threads => "threads",
            Resource::Messages => "messages",
            Resource::Runs => "runs",
            Resource::Goals => "goals",
            Resource::Tasks => "tasks",
            Resource::Bots => "bots",
            Resource::Swarms => "swarms",
            Resource::Subagents => "subagents",
            Resource::Groups => "groups",
            Resource::Memories => "memories",
            Resource::Approvals => "approvals",
            Resource::Skills => "skills",
            Resource::Plugins => "plugins",
            Resource::Models => "models",
            Resource::Providers => "providers",
            Resource::Projects => "projects",
            Resource::Workflows => "workflows",
            Resource::Channels => "channels",
            Resource::Mcp => "mcp",
            Resource::Users => "users",
            Resource::Tokens => "tokens",
            Resource::Settings => "settings",
            Resource::System => "system",
        }
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Resource {
    type Err = UnknownName;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Resource::ALL
            .iter()
            .copied()
            .find(|resource| resource.as_str() == value)
            .ok_or_else(|| UnknownName {
                kind: "resource",
                value: value.to_string(),
            })
    }
}

/// An operation on a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// View the resource.
    Read,
    /// Create a new instance of the resource.
    Create,
    /// Modify an existing instance.
    Write,
    /// Remove an instance.
    Delete,
    /// Invoke the resource (run a task, trigger a workflow, call a tool).
    Execute,
    /// Cancel an in-flight operation without granting broader write or delete access.
    Cancel,
    /// Administer the resource family, including granting access to it.
    Admin,
}

impl Action {
    /// All actions, used to grant a role full access to a resource.
    pub const ALL: &'static [Action] = &[
        Action::Read,
        Action::Create,
        Action::Write,
        Action::Delete,
        Action::Execute,
        Action::Cancel,
        Action::Admin,
    ];

    /// Stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Create => "create",
            Action::Write => "write",
            Action::Delete => "delete",
            Action::Execute => "execute",
            Action::Cancel => "cancel",
            Action::Admin => "admin",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Action {
    type Err = UnknownName;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Action::ALL
            .iter()
            .copied()
            .find(|action| action.as_str() == value)
            .ok_or_else(|| UnknownName {
                kind: "action",
                value: value.to_string(),
            })
    }
}

/// A single authorization grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Permission {
    pub resource: Resource,
    pub action: Action,
}

impl Permission {
    /// Build a permission.
    pub const fn new(resource: Resource, action: Action) -> Self {
        Self { resource, action }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.resource, self.action)
    }
}

impl std::str::FromStr for Permission {
    type Err = AuthzError;

    /// Parse `resource:action` into exactly one permission.
    ///
    /// Wildcards are rejected: a single `Permission` cannot represent "every action",
    /// and silently expanding one here would widen an operator's grant. Scoped tokens
    /// that need wildcard matching go through `parse_permission`, which returns a set.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (resource, action) = value.split_once(':').ok_or_else(|| UnknownName {
            kind: "permission",
            value: value.to_string(),
        })?;
        Ok(Self::new(resource.trim().parse()?, action.trim().parse()?))
    }
}

/// A named role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full access to every resource, including user administration.
    Owner,
    /// Full access to operational resources; may not manage owners.
    Admin,
    /// May run and edit work; may not administer users or settings.
    Operator,
    /// Read-only access.
    Viewer,
}

impl Role {
    /// All roles, used to grant a role full access.
    pub const ALL: &'static [Role] = &[Role::Owner, Role::Admin, Role::Operator, Role::Viewer];

    /// Stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Operator => "operator",
            Role::Viewer => "viewer",
        }
    }

    /// Whether this role may administer user accounts.
    pub fn can_administer_users(&self) -> bool {
        matches!(self, Role::Owner | Role::Admin)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Role {
    type Err = UnknownName;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Role::ALL
            .iter()
            .copied()
            .find(|role| role.as_str() == value)
            .ok_or_else(|| UnknownName {
                kind: "role",
                value: value.to_string(),
            })
    }
}

/// A configuration name that does not resolve to a known enum value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} `{value}`")]
pub struct UnknownName {
    pub kind: &'static str,
    pub value: String,
}

/// Authorization failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthzError {
    #[error(transparent)]
    UnknownName(#[from] UnknownName),
    #[error("role `{role}` has no grant for `{resource}`")]
    UnknownResource { role: String, resource: String },
}

/// A compiled, fail-closed authorization policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RbacPolicy {
    grants: BTreeMap<Role, BTreeSet<Permission>>,
}

impl RbacPolicy {
    /// Build a policy from an explicit role → permission map.
    pub fn from_grants(grants: BTreeMap<Role, BTreeSet<Permission>>) -> Result<Self, AuthzError> {
        Ok(Self { grants })
    }

    /// Compile a policy from configuration text.
    ///
    /// Each grant is `"resource:action"`, or the wildcard `"resource:*"` for every action on a
    /// resource, or `"*:*"` for everything. Unknown names are rejected.
    pub fn from_config(entries: &BTreeMap<String, Vec<String>>) -> Result<Self, AuthzError> {
        let mut grants: BTreeMap<Role, BTreeSet<Permission>> = BTreeMap::new();
        for (role_name, permissions) in entries {
            let role: Role = role_name
                .parse()
                .map_err(|error: UnknownName| AuthzError::UnknownName(error))?;
            let set = grants.entry(role).or_default();
            for permission in permissions {
                set.extend(parse_permission(permission)?);
            }
        }
        Ok(Self { grants })
    }

    /// The built-in default policy.
    ///
    /// `owner` and `admin` may do everything operational; `operator` may run and edit work but
    /// may not administer users or settings; `viewer` may only read.
    pub fn default_policy() -> Self {
        let mut grants: BTreeMap<Role, BTreeSet<Permission>> = BTreeMap::new();
        grants.insert(
            Role::Owner,
            Resource::ALL
                .iter()
                .flat_map(|resource| {
                    Action::ALL
                        .iter()
                        .map(move |action| Permission::new(*resource, *action))
                })
                .collect(),
        );
        grants.insert(
            Role::Admin,
            Resource::ALL
                .iter()
                .filter(|resource| !matches!(resource, Resource::Users))
                .flat_map(|resource| {
                    Action::ALL
                        .iter()
                        .filter(|action| !matches!(action, Action::Admin))
                        .map(move |action| Permission::new(*resource, *action))
                })
                .collect(),
        );
        grants.insert(
            Role::Operator,
            [
                Resource::Threads,
                Resource::Messages,
                Resource::Runs,
                Resource::Goals,
                Resource::Tasks,
                Resource::Bots,
                Resource::Swarms,
                Resource::Subagents,
                Resource::Groups,
                Resource::Memories,
                Resource::Approvals,
                Resource::Skills,
                Resource::Models,
                Resource::Projects,
                Resource::Workflows,
                Resource::Channels,
            ]
            .into_iter()
            .flat_map(|resource| {
                [
                    Action::Read,
                    Action::Create,
                    Action::Write,
                    Action::Delete,
                    Action::Execute,
                    Action::Cancel,
                ]
                .into_iter()
                .map(move |action| Permission::new(resource, action))
            })
            .collect(),
        );
        grants.insert(
            Role::Viewer,
            Resource::ALL
                .iter()
                .map(|resource| Permission::new(*resource, Action::Read))
                .collect(),
        );
        Self { grants }
    }

    /// The permissions granted to a role.
    pub fn grants_for(&self, role: Role) -> Option<&BTreeSet<Permission>> {
        self.grants.get(&role)
    }

    /// Whether the principal holds the permission.
    ///
    /// A principal with no roles holds no permission. Scoped personal access tokens may only
    /// *narrow* the permissions of the underlying user, never widen them.
    pub fn allows(&self, principal: &Principal, permission: Permission) -> bool {
        if !principal.is_authenticated() {
            return false;
        }
        let allowed = principal
            .roles
            .iter()
            .filter_map(|role| self.grants.get(role))
            .any(|set| set.contains(&permission));
        if !allowed {
            return false;
        }
        if principal.scopes.is_empty() {
            return true;
        }
        // A scoped token is only valid for the resources named in its scope.
        let scope = format!("{}:{}", permission.resource, permission.action);
        let resource_scope = permission.resource.as_str().to_string();
        principal.scopes.contains(&scope)
            || principal.scopes.contains(&resource_scope)
            || principal.scopes.contains("*")
    }
}

fn parse_permission(value: &str) -> Result<BTreeSet<Permission>, AuthzError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(BTreeSet::new());
    }
    if value == "*:*" {
        return Ok(Resource::ALL
            .iter()
            .flat_map(|resource| {
                Action::ALL
                    .iter()
                    .map(move |action| Permission::new(*resource, *action))
            })
            .collect());
    }
    let (resource_name, action_name) = value.split_once(':').ok_or_else(|| {
        AuthzError::UnknownName(UnknownName {
            kind: "permission",
            value: value.to_string(),
        })
    })?;
    let resource: Resource = resource_name
        .parse()
        .map_err(|error: UnknownName| AuthzError::UnknownName(error))?;
    if action_name == "*" {
        return Ok(Action::ALL
            .iter()
            .map(|action| Permission::new(resource, *action))
            .collect());
    }
    let action: Action = action_name
        .parse()
        .map_err(|error: UnknownName| AuthzError::UnknownName(error))?;
    Ok(BTreeSet::from([Permission::new(resource, action)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::principal::UserId;

    fn principal_with(roles: &[Role]) -> Principal {
        Principal {
            id: UserId::new(),
            kind: crate::identity::principal::PrincipalKind::Session,
            email: Some("a@b.c".into()),
            display_name: None,
            roles: roles.iter().copied().collect(),
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[test]
    fn anonymous_is_denied_everything() {
        let policy = RbacPolicy::default_policy();
        assert!(!policy.allows(
            &Principal::anonymous(),
            Permission::new(Resource::Threads, Action::Read)
        ));
    }

    #[test]
    fn owner_may_administer_users() {
        let policy = RbacPolicy::default_policy();
        let owner = principal_with(&[Role::Owner]);
        assert!(policy.allows(&owner, Permission::new(Resource::Users, Action::Admin)));
    }

    #[test]
    fn operator_may_run_tasks_but_not_administer_users() {
        let policy = RbacPolicy::default_policy();
        let operator = principal_with(&[Role::Operator]);
        assert!(policy.allows(&operator, Permission::new(Resource::Tasks, Action::Execute)));
        assert!(!policy.allows(&operator, Permission::new(Resource::Users, Action::Admin)));
        assert!(!policy.allows(
            &operator,
            Permission::new(Resource::Settings, Action::Write)
        ));
    }

    #[test]
    fn run_cancellation_is_a_distinct_operator_permission() {
        let policy = RbacPolicy::default_policy();
        let operator = principal_with(&[Role::Operator]);
        let cancel = "runs:cancel".parse::<Permission>().unwrap();
        assert_eq!(cancel, Permission::new(Resource::Runs, Action::Cancel));
        assert!(policy.allows(&operator, cancel));
    }

    #[test]
    fn viewer_is_read_only() {
        let policy = RbacPolicy::default_policy();
        let viewer = principal_with(&[Role::Viewer]);
        assert!(policy.allows(&viewer, Permission::new(Resource::Threads, Action::Read)));
        assert!(!policy.allows(&viewer, Permission::new(Resource::Threads, Action::Write)));
    }

    #[test]
    fn unknown_role_is_rejected_at_compile_time() {
        let mut grants = BTreeMap::new();
        grants.insert("wizard".to_string(), vec!["threads:read".to_string()]);
        let error = RbacPolicy::from_config(&grants).unwrap_err();
        assert!(matches!(error, AuthzError::UnknownName(_)));
    }

    #[test]
    fn unknown_permission_is_rejected_at_compile_time() {
        let mut grants = BTreeMap::new();
        grants.insert("viewer".to_string(), vec!["teapots:read".to_string()]);
        assert!(RbacPolicy::from_config(&grants).is_err());
    }

    #[test]
    fn scope_can_only_narrow() {
        let policy = RbacPolicy::default_policy();
        let mut principal = principal_with(&[Role::Operator]);
        principal.scopes.insert("threads:read".to_string());
        assert!(policy.allows(&principal, Permission::new(Resource::Threads, Action::Read)));
        assert!(!policy.allows(
            &principal,
            Permission::new(Resource::Tasks, Action::Execute)
        ));
    }

    #[test]
    fn wildcard_permission_parses() {
        let mut grants = BTreeMap::new();
        grants.insert("operator".to_string(), vec!["threads:*".to_string()]);
        let policy = RbacPolicy::from_config(&grants).unwrap();
        let operator = principal_with(&[Role::Operator]);
        assert!(policy.allows(
            &operator,
            Permission::new(Resource::Threads, Action::Delete)
        ));
        assert!(!policy.allows(&operator, Permission::new(Resource::Tasks, Action::Read)));
    }
}
