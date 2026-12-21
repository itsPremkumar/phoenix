//! Attribution of flattened `mcp.<server>.<tool>` tool names.
//!
//! MCP server ids are opaque strings and may contain dots (`github.com`), and
//! MCP tool names may contain dots as well. Splitting the flattened name at the
//! first dot after `mcp.` therefore attributes `mcp.github.com.create_issue` to
//! `github`, which hides a granted dotted server's tools and exposes an
//! ungranted dotted server through its prefix.
//!
//! The rule shared by every consumer (catalogue filtering, MCP dispatch and
//! durable task submission) is: a name belongs to the **longest known server
//! id** that prefixes it, followed by a dot. A server id without a dot is
//! attributed exactly as it was before.

/// Split `mcp.<server>.<tool>` using the longest server id in `servers`.
///
/// Returns the matched server and the remaining tool name, or `None` when the
/// name is not MCP-shaped or no known server prefixes it. Callers that only
/// report diagnostics may fall back to the first dot segment; dispatch must
/// never do that.
pub fn attribute_server<'name, 'server, I>(
    name: &'name str,
    servers: I,
) -> Option<(&'server str, &'name str)>
where
    I: IntoIterator<Item = &'server str>,
{
    let rest = name.strip_prefix("mcp.")?;
    servers
        .into_iter()
        .filter(|server| !server.is_empty())
        .filter_map(|server| {
            rest.strip_prefix(server)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .map(|tool| (server, tool))
        })
        .filter(|(_, tool)| !tool.is_empty())
        .max_by_key(|(server, _)| server.len())
}

#[cfg(test)]
mod tests {
    use super::attribute_server;

    #[test]
    fn the_longest_known_server_wins_over_its_prefix() {
        let servers = ["github", "github.com"];
        assert_eq!(
            attribute_server("mcp.github.com.create_issue", servers),
            Some(("github.com", "create_issue"))
        );
        assert_eq!(
            attribute_server("mcp.github.create_issue", servers),
            Some(("github", "create_issue"))
        );
    }

    #[test]
    fn dot_free_server_ids_are_unchanged() {
        let servers = ["alpha", "beta"];
        assert_eq!(
            attribute_server("mcp.alpha.probe", servers),
            Some(("alpha", "probe"))
        );
        assert_eq!(
            attribute_server("mcp.beta.probe", servers),
            Some(("beta", "probe"))
        );
    }

    #[test]
    fn a_server_must_be_followed_by_a_dot_and_a_tool() {
        let servers = ["alpha"];
        assert_eq!(attribute_server("mcp.alphabet.probe", servers), None);
        assert_eq!(attribute_server("mcp.alpha", servers), None);
        assert_eq!(attribute_server("mcp.alpha.", servers), None);
        assert_eq!(attribute_server("mcp.gamma.probe", servers), None);
        assert_eq!(attribute_server("shell_exec", servers), None);
        assert_eq!(attribute_server("mcp.", servers), None);
    }
}
