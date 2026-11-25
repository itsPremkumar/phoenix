#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::struct_excessive_bools, clippy::fn_params_excessive_bools)]
#![allow(clippy::large_futures)]
#![allow(clippy::unnecessary_wraps)]

use phoenix_agent_terminal_ui::session::{parse_jsonl, JsonlSessionStream, SessionStream};
use phoenix_agent_terminal_ui::theme::{ColorMode, Theme};
use phoenix_agent_terminal_ui::view::AgentView;

const TABLE_SESSION: &str = concat!(
    r#"{"type":"message","message":{"role":"user","content":[{"type":"text","text":"show the table"}],"timestamp":1}}"#,
    "\n",
    r#"{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"Status board:\n\n| Task | State | Notes |\n| --- | --- | --- |\n| alpha | done | shipped |\n| beta 数据 | running | wraps when narrow |\n\nSee the [docs](https://example.com/docs) and the [changelog](https://example.com/log)."}],"api":"faux:1","provider":"faux","model":"faux-1","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":2}}"#,
    "\n",
);

fn frame_text(session: &str, width: u16, height: u16) -> Vec<String> {
    let entries = parse_jsonl(session).expect("session parses");
    let mut stream = JsonlSessionStream::from_entries(entries);
    let mut view = AgentView::new(Theme::builtin("phoenix", ColorMode::TrueColor));
    while let phoenix_agent_terminal_ui::session::SessionEvent::Item(item) =
        stream.poll().expect("poll")
    {
        view.push(item);
    }
    phoenix_agent_terminal_ui::hyperlinks::set_hyperlinks_override(Some(false));
    let rows = phoenix_agent_terminal_ui::app::render_frame_text(&mut view, width, height);
    phoenix_agent_terminal_ui::hyperlinks::set_hyperlinks_override(None);
    rows
}

#[test]
fn replayed_table_renders_boxed_aligned_rows() {
    let rows = frame_text(TABLE_SESSION, 100, 30);
    let flat = rows.join("\n");
    assert!(
        flat.contains("┌───────────┬─────────┬───────────────────┐"),
        "top border: {flat}"
    );
    assert!(
        flat.contains("│ Task      │ State   │ Notes             │"),
        "header row: {flat}"
    );
    assert!(
        flat.contains("│ beta 数据 │ running │ wraps when narrow │"),
        "mixed-width row: {flat}"
    );
    assert!(
        flat.contains("└───────────┴─────────┴───────────────────┘"),
        "bottom border: {flat}"
    );
    assert!(
        flat.contains("docs (https://example.com/docs)"),
        "link row: {flat}"
    );
    assert!(flat.contains("example.com/log)"), "link row 2: {flat}");
}

#[test]
fn replayed_table_narrow_terminal_falls_back_to_raw() {
    let rows = frame_text(TABLE_SESSION, 12, 60);
    let flat = rows.join("\n");
    assert!(!flat.contains('┌'), "no box at 12 columns: {flat}");
    assert!(
        flat.contains("State"),
        "raw fallback keeps the source: {flat}"
    );
}
