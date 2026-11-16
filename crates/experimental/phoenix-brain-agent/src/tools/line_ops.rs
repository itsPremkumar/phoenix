pub(crate) fn line_spans(content: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (i, byte) in content.bytes().enumerate() {
        if byte == b'\n' {
            spans.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < content.len() {
        spans.push((start, content.len()));
    }
    spans
}

fn slice(content: &str, start: usize, end: usize) -> &str {
    content
        .get(start..end)
        .expect("line_ops indices come from line_spans, which yields char boundaries")
}

pub(crate) fn eol_at(content: &str, spans: &[(usize, usize)], index: usize) -> &'static str {
    if index < spans.len() {
        let line = slice(content, spans[index].0, spans[index].1);
        if line.contains("\r\n") {
            return "\r\n";
        }
    }
    if index > 0
        && let Some(&(start, end)) = spans.get(index - 1)
        && slice(content, start, end).contains("\r\n")
    {
        return "\r\n";
    }
    "\n"
}

pub(crate) fn dominant_eol(content: &str) -> &'static str {
    let crlf = content.matches("\r\n").count();
    let lf = content.matches('\n').count().saturating_sub(crlf);
    if crlf > lf { "\r\n" } else { "\n" }
}

pub(crate) fn with_eol(text: &str, eol: &str) -> String {
    let lf = text.replace("\r\n", "\n");
    let block = lf.strip_suffix('\n').unwrap_or(&lf);
    if eol == "\n" {
        block.to_string()
    } else {
        block.replace('\n', eol)
    }
}

fn splice(content: &str, start: usize, end: usize, body: &str) -> String {
    let mut out = String::with_capacity(content.len() - (end - start) + body.len());
    out.push_str(slice(content, 0, start));
    out.push_str(body);
    out.push_str(slice(content, end, content.len()));
    out
}

pub(crate) fn replace_lines(content: &str, start: usize, end: usize, new_text: &str) -> String {
    let spans = line_spans(content);
    let eol = eol_at(content, &spans, start);
    let region_start = spans[start].0;
    let region_end = spans[end].1;
    let region_terminated = slice(content, region_start, region_end).ends_with('\n');

    let mut body = with_eol(new_text, eol);
    if region_terminated {
        body.push_str(eol);
    }
    splice(content, region_start, region_end, &body)
}

pub(crate) fn insert_line(content: &str, line: usize, text: &str) -> String {
    let spans = line_spans(content);
    let offset = if line < spans.len() {
        spans[line].0
    } else {
        content.len()
    };
    let eol = eol_at(content, &spans, line.min(spans.len().saturating_sub(1)));

    let at_eof = offset == content.len();
    let mut body = String::new();
    if offset > 0 && !slice(content, 0, offset).ends_with('\n') {
        body.push_str(eol);
    }
    body.push_str(&with_eol(text, eol));
    if !at_eof || content.ends_with('\n') {
        body.push_str(eol);
    }
    splice(content, offset, offset, &body)
}

pub(crate) fn delete_lines(content: &str, start: usize, end: usize) -> String {
    let spans = line_spans(content);
    splice(content, spans[start].0, spans[end].1, "")
}
