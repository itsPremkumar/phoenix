use std::io::Read;

fn main() {
    let path = std::env::args().nth(1).expect("corpus path");
    let mut raw = String::new();
    std::fs::File::open(&path)
        .expect("open corpus")
        .read_to_string(&mut raw)
        .expect("read corpus");
    let cases: Vec<(String, usize)> = serde_json::from_str(&raw).expect("parse corpus");
    let mut out = String::from("[");
    for (i, (line, width)) in cases.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let chunks = phoenix_agent_terminal_ui::editor::word_wrap_line(line, *width, None);
        out.push('[');
        for (j, c) in chunks.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            out.push_str(
                &serde_json::json!({
                    "text": c.text,
                    "startIndex": c.start_index,
                    "endIndex": c.end_index,
                })
                .to_string(),
            );
        }
        out.push(']');
    }
    out.push(']');
    println!("{out}");
}
