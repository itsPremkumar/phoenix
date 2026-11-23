use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginFamily {
    Research,
    BrowserComputerUse,
    Productivity,
    Communication,
    DocumentsOffice,
    DataAnalytics,
    MediaCreative,
    BusinessOperations,
    CodingDevops,
    SystemDevice,
    PersonalKnowledge,
    Interoperability,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueEntry {
    pub family: PluginFamily,
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub capabilities: &'static [&'static str],
}

pub const UNIVERSAL_CATALOGUE: &[CatalogueEntry] = &[
    CatalogueEntry {
        family: PluginFamily::Research,
        id: "phoenix.research.web_search",
        name: "Web Search",
        description: "Brave, Tavily, DuckDuckGo web search adapters with query expansion.",
        capabilities: &["web.search", "web.rank"],
    },
    CatalogueEntry {
        family: PluginFamily::Research,
        id: "phoenix.research.deep_research",
        name: "Deep Research",
        description: "Multi-source evidence collection and cross-source claim verification.",
        capabilities: &["research.plan", "research.verify_claims"],
    },
    CatalogueEntry {
        family: PluginFamily::Research,
        id: "phoenix.research.website_reader",
        name: "Website Reader",
        description: "DOM readability parsing, link discovery, and page diff monitoring.",
        capabilities: &["web.read", "web.diff"],
    },
    CatalogueEntry {
        family: PluginFamily::BrowserComputerUse,
        id: "phoenix.browser.session",
        name: "Browser Operator",
        description: "Headless Playwright / CDP session controller with visual grounding.",
        capabilities: &["browser.navigate", "browser.click", "browser.fill_form"],
    },
    CatalogueEntry {
        family: PluginFamily::Productivity,
        id: "phoenix.productivity.email",
        name: "Email Assistant",
        description: "IMAP/SMTP and Workspace email triage, search, and draft preparation.",
        capabilities: &["email.read", "email.draft", "email.send"],
    },
    CatalogueEntry {
        family: PluginFamily::Productivity,
        id: "phoenix.productivity.calendar",
        name: "Calendar Assistant",
        description: "CalDAV & Google Calendar scheduling, conflict check, and meeting briefs.",
        capabilities: &["calendar.read", "calendar.create_event"],
    },
    CatalogueEntry {
        family: PluginFamily::Communication,
        id: "phoenix.communication.slack",
        name: "Slack Adapter",
        description: "Slack Bolt webhook receiver, thread replies, and Block Kit builder.",
        capabilities: &["slack.send", "slack.listen"],
    },
    CatalogueEntry {
        family: PluginFamily::Communication,
        id: "phoenix.communication.feishu",
        name: "Feishu / Lark Adapter",
        description: "Feishu events, interactive card elements, and topic thread router.",
        capabilities: &["feishu.send_card", "feishu.reply_topic"],
    },
    CatalogueEntry {
        family: PluginFamily::DocumentsOffice,
        id: "phoenix.documents.pdf",
        name: "PDF Engine",
        description: "Sandboxed PDF text extraction, OCR, and LaTeX PDF report generation.",
        capabilities: &["pdf.extract_text", "pdf.generate"],
    },
    CatalogueEntry {
        family: PluginFamily::DocumentsOffice,
        id: "phoenix.documents.office",
        name: "DOCX & XLSX Processor",
        description: "Word document and Excel spreadsheet reading, editing, and templating.",
        capabilities: &["docx.edit", "xlsx.calculate"],
    },
    CatalogueEntry {
        family: PluginFamily::DataAnalytics,
        id: "phoenix.data.analytics",
        name: "Polars & SQL Analytics",
        description: "High-speed in-memory data cleaning, SQL connectors, and SVG chart rendering.",
        capabilities: &["data.query_sql", "data.transform", "data.render_chart"],
    },
    CatalogueEntry {
        family: PluginFamily::MediaCreative,
        id: "phoenix.media.whisper",
        name: "Audio Transcription",
        description: "Local Whisper.cpp and API voice transcription.",
        capabilities: &["media.transcribe_audio"],
    },
    CatalogueEntry {
        family: PluginFamily::BusinessOperations,
        id: "phoenix.business.crm",
        name: "CRM & Pipeline Assistant",
        description: "HubSpot, Salesforce, Bigin lead pipeline reader and invoice parser.",
        capabilities: &["crm.read_deals", "invoice.parse"],
    },
    CatalogueEntry {
        family: PluginFamily::CodingDevops,
        id: "phoenix.coding.git_worktrees",
        name: "Git Worktrees & Auto-Merge",
        description: "Isolated git worktree lifecycle and automated pull request verification.",
        capabilities: &["git.worktree", "git.automerge_verify"],
    },
    CatalogueEntry {
        family: PluginFamily::SystemDevice,
        id: "phoenix.system.diagnostics",
        name: "System Diagnostics & Filesystem Watcher",
        description: "CPU/RAM/Disk vitals monitoring and notify-rs directory change detector.",
        capabilities: &["system.vitals", "fs.watch"],
    },
    CatalogueEntry {
        family: PluginFamily::PersonalKnowledge,
        id: "phoenix.knowledge.second_brain",
        name: "Second Brain GraphRAG",
        description: "Markdown note indexing, bi-directional entity linking, and memory retrieval.",
        capabilities: &["memory.recall", "knowledge.link_entities"],
    },
    CatalogueEntry {
        family: PluginFamily::Interoperability,
        id: "phoenix.interop.mcp",
        name: "Model Context Protocol (MCP) Bridge",
        description: "Standardized MCP client and server host for third-party tools.",
        capabilities: &["mcp.call_tool", "mcp.list_resources"],
    },
];

pub fn get_catalogue_by_family(family: PluginFamily) -> Vec<&'static CatalogueEntry> {
    UNIVERSAL_CATALOGUE
        .iter()
        .filter(|e| e.family == family)
        .collect()
}
