//! Slack helpers.

/// Split a Slack message into chunks of at most `max` characters,
/// preferring paragraph and line boundaries.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    if text.chars().count() <= max {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for paragraph in text.split("\n\n") {
        if current.chars().count() + paragraph.chars().count() + 2 > max
            && !current.is_empty()
        {
            chunks.push(std::mem::take(&mut current));
        }
        if paragraph.chars().count() > max {
            for line in paragraph.split('\n') {
                if current.chars().count() + line.chars().count() + 1 > max
                    && !current.is_empty()
                {
                    chunks.push(std::mem::take(&mut current));
                }
                let mut start = 0;
                while start < line.len() {
                    let mut end = (start + max).min(line.len());
                    while !line.is_char_boundary(end) {
                        end += 1;
                    }
                    let piece = &line[start..end];
                    if !current.is_empty() {
                        current.push('\n');
                    }
                    current.push_str(piece);
                    start = end;
                }
            }
        } else {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(paragraph);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}
