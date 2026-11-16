use super::types::{McInboxItem, McInboxKind};
use crate::rsi_proposals::{CommandProposal, ProposalsStore, SkillProposal, ToolProposal};

pub fn list() -> Vec<McInboxItem> {
    list_with_store(&ProposalsStore::new())
}

pub fn list_with_store(store: &ProposalsStore) -> Vec<McInboxItem> {
    let mut items: Vec<McInboxItem> = store
        .list_tool_proposals()
        .into_iter()
        .map(item_from_tool)
        .chain(
            store
                .list_command_proposals()
                .into_iter()
                .map(item_from_command),
        )
        .chain(
            store
                .list_skill_proposals()
                .into_iter()
                .map(item_from_skill),
        )
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.created_at));
    items
}

fn item_from_tool(p: ToolProposal) -> McInboxItem {
    let summary = match (&p.def.command, &p.def.url) {
        (Some(cmd), _) => format!("shell: {cmd}"),
        (_, Some(url)) => format!("{} {}", p.def.method.as_deref().unwrap_or("GET"), url),
        _ => "(no command / url)".to_string(),
    };
    McInboxItem {
        id: p.id,
        label: p.def.name,
        summary,
        kind: McInboxKind::ProposedTool,
        source: p.proposer,
        created_at: p.created_at,
        detail: None,
    }
}

fn item_from_command(p: CommandProposal) -> McInboxItem {
    let summary = if p.command.prompt.is_empty() {
        format!("({})", p.command.action)
    } else {
        p.command.prompt.clone()
    };
    McInboxItem {
        id: p.id,
        label: p.command.name,
        summary,
        kind: McInboxKind::ProposedCommand,
        source: p.proposer,
        created_at: p.created_at,
        detail: None,
    }
}

fn item_from_skill(p: SkillProposal) -> McInboxItem {
    McInboxItem {
        id: p.id,
        label: p.skill.name,
        summary: p.skill.description,
        kind: McInboxKind::ProposedSkill,
        source: p.proposer,
        created_at: p.created_at,
        detail: None,
    }
}
