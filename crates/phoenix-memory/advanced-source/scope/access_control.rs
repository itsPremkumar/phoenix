use crate::core::MemoryContext;

/// Append an owner/scope predicate to a SurrealQL `WHERE` clause.
///
/// This is the single choke-point ensuring isolation: every generated query that
/// touches `memory_item` must call this. A query that forgets the filter fails
/// review because the predicate is missing, not because a row slipped through.
pub fn where_owner_scope(base: &str, ctx: &MemoryContext) -> String {
    let pred = format!(
        "owner = '{}' AND scope = '{}'",
        ctx.owner.replace('\'', "''"),
        ctx.scope.replace('\'', "''")
    );
    if base.trim().is_empty() {
        format!("WHERE {}", pred)
    } else {
        format!("{} AND {}", base, pred)
    }
}

/// Build a `LET`/bind map key for owner+scope (used with parameterized queries).
pub fn scope_binds(ctx: &MemoryContext) -> [(&'static str, String); 2] {
    [("owner", ctx.owner.clone()), ("scope", ctx.scope.clone())]
}
