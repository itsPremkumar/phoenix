use crate::html::{self, Node};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub title: String,
    pub description: String,
    pub canonical: String,
    pub site_name: String,
    pub language: String,
    pub published: String,
    pub author: String,
    pub image: String,
}

impl PageMeta {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.description.is_empty()
            && self.canonical.is_empty()
            && self.site_name.is_empty()
            && self.published.is_empty()
            && self.author.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Readable {
    pub title: String,
    pub text: String,
    pub markdown: String,
    pub excerpt: String,
    pub word_count: usize,
    pub meta: PageMeta,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub caption: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

const FURNITURE_MARKERS: &[&str] = &[
    "nav",
    "menu",
    "sidebar",
    "footer",
    "header",
    "masthead",
    "banner",
    "comment",
    "comments",
    "share",
    "social",
    "promo",
    "advert",
    "ads",
    "sponsor",
    "breadcrumb",
    "cookie",
    "consent",
    "pagination",
    "pager",
    "related",
    "recommend",
    "popup",
    "modal",
    "subscribe",
    "newsletter",
    "skip-link",
    "screen-reader",
    "sr-only",
    "visually-hidden",
    "toolbar",
    "widget",
    "tags-list",
    "author-box",
    "vector",
    "mw-panel",
    "catlinks",
    "printfooter",
    "mw-jump",
];

const FURNITURE_TAGS: &[&str] = &[
    "nav", "footer", "header", "aside", "form", "button", "select", "textarea", "input", "svg",
    "iframe", "figure",
];

const TEXT_BLOCK_TAGS: &[&str] = &[
    "p",
    "li",
    "td",
    "th",
    "dd",
    "dt",
    "blockquote",
    "pre",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "figcaption",
    "address",
    "summary",
    "caption",
];

pub const MAX_CONTENT_CHARS: usize = 120_000;

pub fn extract_meta(html: &str) -> PageMeta {
    let root = html::parse(html);
    let mut meta = PageMeta::default();
    for node in root.find_all("meta") {
        let Some(key) = node.attr("property").or_else(|| node.attr("name")) else {
            continue;
        };
        let Some(content) = node.attr("content") else {
            continue;
        };
        let content = content.trim();
        if content.is_empty() {
            continue;
        }
        match key.to_ascii_lowercase().as_str() {
            "og:title" | "twitter:title" => {
                if meta.title.is_empty() {
                    meta.title = content.to_string();
                }
            }
            "og:description" | "twitter:description" | "description" => {
                if meta.description.is_empty() {
                    meta.description = content.to_string();
                }
            }
            "og:site_name" | "application-name" => {
                if meta.site_name.is_empty() {
                    meta.site_name = content.to_string();
                }
            }
            "og:image" | "twitter:image" => {
                if meta.image.is_empty() {
                    meta.image = content.to_string();
                }
            }
            "article:published_time" | "og:published_time" | "date" | "pubdate" => {
                if meta.published.is_empty() {
                    meta.published = content.to_string();
                }
            }
            "author" | "article:author" | "og:article:author" => {
                if meta.author.is_empty() {
                    meta.author = content.to_string();
                }
            }
            _ => {}
        }
    }
    for node in root.find_all("html") {
        if let Some(language) = node.attr("lang") {
            meta.language = language.trim().to_string();
            break;
        }
    }
    for node in root.find_all("link") {
        let Some(rel) = node.attr("rel") else {
            continue;
        };
        if rel
            .split_whitespace()
            .any(|value| value.eq_ignore_ascii_case("canonical"))
        {
            if let Some(href) = node.attr("href") {
                meta.canonical = href.trim().to_string();
            }
        }
    }
    if meta.title.is_empty() {
        if let Some(title) = root.find("title") {
            meta.title = title.text_content().trim().to_string();
        }
    }
    meta
}

pub fn readable(html: &str) -> Readable {
    let root = html::parse(html);
    let meta = extract_meta(html);
    let content = find_content(&root);
    let Some(content) = content else {
        let text = html_to_text(html);
        return Readable {
            title: meta.title.clone(),
            word_count: count_words(&text),
            excerpt: first_paragraph(&text),
            text,
            markdown: String::new(),
            meta,
        };
    };
    let markdown = match content {
        Content::One(node) => to_markdown(node),
        Content::Many(nodes) => {
            let mut out = String::new();
            for node in nodes {
                out.push_str(&to_markdown(node));
                out.push_str("\n\n");
            }
            collapse_blank_lines(&out)
        }
    };
    let text = markdown_to_text(&markdown);
    let text = trim_to(&text, MAX_CONTENT_CHARS);
    Readable {
        title: meta.title.clone(),
        excerpt: first_paragraph(&text),
        word_count: count_words(&text),
        text,
        markdown,
        meta,
    }
}

enum Content<'a> {
    One(&'a Node),
    Many(Vec<&'a Node>),
}

fn find_content(root: &Node) -> Option<Content<'_>> {
    let mut best: Option<(&Node, Option<&Node>, f64)> = None;
    find_best(root, None, &mut best);
    let (best, parent, value) = best?;
    if value <= 0.0 {
        return None;
    }
    if !TEXT_BLOCK_TAGS.contains(&best.tag.as_str()) {
        return Some(Content::One(best));
    }
    let Some(parent) = parent else {
        return Some(Content::One(best));
    };
    if matches!(parent.tag.as_str(), "html" | "body") {
        let threshold = score(best) * 0.25;
        let blocks: Vec<&Node> = parent
            .children
            .iter()
            .filter(|child| !child.is_text() && score(child) >= threshold)
            .collect();
        if blocks.len() > 1 {
            return Some(Content::Many(blocks));
        }
        return Some(Content::One(best));
    }
    Some(Content::One(parent))
}

fn find_best<'a>(
    node: &'a Node,
    parent: Option<&'a Node>,
    best: &mut Option<(&'a Node, Option<&'a Node>, f64)>,
) {
    if !node.is_text() && !is_document(node) {
        let value = score(node);
        if value > best.map(|(_, _, current)| current).unwrap_or(0.0) {
            *best = Some((node, parent, value));
        }
    }
    for child in &node.children {
        find_best(child, Some(node), best);
    }
}

fn is_document(node: &Node) -> bool {
    matches!(node.tag.as_str(), "html" | "body" | crate::html::ROOT_TAG)
}

fn score(node: &Node) -> f64 {
    if node.is_text() {
        return 0.0;
    }
    if FURNITURE_TAGS.contains(&node.tag.as_str()) {
        return 0.0;
    }
    if is_furniture(node) {
        return 0.0;
    }
    let text = node.visible_text();
    let text_len = text.trim().len() as f64;
    if text_len < 25.0 {
        return 0.0;
    }
    let link_len = link_text_length(node) as f64;
    let link_density = (link_len / text_len).clamp(0.0, 1.0);
    let value = (text_len - link_len) * (1.0 - link_density);
    if TEXT_BLOCK_TAGS.contains(&node.tag.as_str()) {
        value * 1.15
    } else {
        value
    }
}

fn is_furniture(node: &Node) -> bool {
    let mut haystack = String::new();
    if let Some(class) = node.attr("class") {
        haystack.push_str(class);
        haystack.push(' ');
    }
    if let Some(id) = node.attr("id") {
        haystack.push_str(id);
    }
    if haystack.is_empty() {
        return false;
    }
    let lower = haystack.to_lowercase();
    FURNITURE_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

fn link_text_length(node: &Node) -> usize {
    let mut total = 0usize;
    for anchor in node.find_all("a") {
        total += anchor.visible_text().trim().len();
    }
    total
}

pub fn html_to_text(html: &str) -> String {
    let root = html::parse(html);
    let mut out = String::new();
    write_text(&root, &mut out);
    collapse_blank_lines(&out)
}

fn write_text(node: &Node, out: &mut String) {
    if node.is_text() {
        out.push_str(&html::decode_entities(&node.text));
        return;
    }
    if matches!(
        node.tag.as_str(),
        "script" | "style" | "noscript" | "template" | "svg" | "head" | "iframe"
    ) {
        return;
    }
    let block = is_block(&node.tag);
    if block {
        out.push('\n');
    }
    for child in &node.children {
        write_text(child, out);
    }
    if block {
        out.push('\n');
    }
}

fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "br"
            | "li"
            | "tr"
            | "td"
            | "th"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "blockquote"
            | "pre"
            | "table"
            | "main"
            | "figure"
            | "figcaption"
            | "dl"
            | "dt"
            | "dd"
            | "hr"
    )
}

pub fn html_to_markdown(html: &str) -> String {
    let root = html::parse(html);
    to_markdown(&root)
}

fn to_markdown(node: &Node) -> String {
    let mut out = String::new();
    write_markdown(node, &mut out, &mut MarkdownState::default());
    collapse_blank_lines(&out)
}

#[derive(Debug, Default)]
struct MarkdownState {
    list: Option<(String, usize)>,
    quote_depth: usize,
}

fn write_markdown(node: &Node, out: &mut String, state: &mut MarkdownState) {
    if node.is_text() {
        let text = html::decode_entities(&node.text);
        if !text.trim().is_empty() || !out.is_empty() {
            out.push_str(&text);
        }
        return;
    }
    match node.tag.as_str() {
        "script" | "style" | "noscript" | "template" | "svg" | "head" | "iframe" | "form"
        | "button" | "input" | "select" | "textarea" => return,
        "br" => {
            out.push_str("\n");
            return;
        }
        "hr" => {
            out.push_str("\n\n---\n\n");
            return;
        }
        "img" => {
            let alt = node.attr("alt").unwrap_or_default();
            let src = node.attr("src").unwrap_or_default();
            if !src.is_empty() {
                out.push_str(&format!("![{alt}]({src})"));
            }
            return;
        }
        _ => {}
    }
    let heading = match node.tag.as_str() {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    };
    if let Some(level) = heading {
        out.push_str("\n\n");
        for _ in 0..level {
            out.push('#');
        }
        out.push(' ');
        for child in &node.children {
            write_markdown(child, out, state);
        }
        out.push('\n');
        return;
    }
    let is_list = matches!(node.tag.as_str(), "ul" | "ol");
    if is_list {
        let previous = state.list.clone();
        state.list = Some((node.tag.clone(), 0));
        out.push('\n');
        for child in &node.children {
            write_markdown(child, out, state);
        }
        state.list = previous;
        out.push('\n');
        return;
    }
    if node.tag == "li" {
        let marker = {
            let list = state.list.as_ref();
            match list {
                Some((tag, count)) => {
                    if tag == "ol" {
                        format!("{}. ", count + 1)
                    } else {
                        "- ".to_string()
                    }
                }
                None => "- ".to_string(),
            }
        };
        if let Some((tag, count)) = state.list.as_mut() {
            if tag == "ol" {
                *count += 1;
            }
        }
        out.push('\n');
        for _ in 0..state.quote_depth {
            out.push_str("> ");
        }
        out.push_str(&marker);
        let mut inner = String::new();
        for child in &node.children {
            write_markdown(child, &mut inner, state);
        }
        out.push_str(inner.trim());
        out.push('\n');
        return;
    }
    if node.tag == "blockquote" {
        state.quote_depth += 1;
        let mut inner = String::new();
        for child in &node.children {
            write_markdown(child, &mut inner, state);
        }
        state.quote_depth -= 1;
        for line in inner.trim().lines() {
            out.push_str("\n> ");
            out.push_str(line.trim_start());
        }
        out.push('\n');
        return;
    }
    if node.tag == "pre" {
        let mut inner = String::new();
        for child in &node.children {
            write_markdown(child, &mut inner, state);
        }
        out.push_str("\n\n```\n");
        out.push_str(inner.trim());
        out.push_str("\n```\n");
        return;
    }
    if node.tag == "code" {
        let inner = node.visible_text();
        out.push('`');
        out.push_str(inner.trim());
        out.push('`');
        return;
    }
    if node.tag == "a" {
        let text = node.text_content();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let href = node.attr("href").unwrap_or_default();
        if href.is_empty() {
            out.push_str(&text);
        } else if text.is_empty() {
            out.push_str(&format!("<{href}>"));
        } else {
            out.push_str(&format!("[{text}]({href})"));
        }
        return;
    }
    if matches!(node.tag.as_str(), "strong" | "b") {
        let inner = node.text_content();
        out.push_str(&format!("**{}**", inner.trim()));
        return;
    }
    if matches!(node.tag.as_str(), "em" | "i") {
        let inner = node.text_content();
        out.push_str(&format!("*{}*", inner.trim()));
        return;
    }
    if node.tag == "p" || node.tag == "div" || node.tag == "section" || node.tag == "article" {
        let mut inner = String::new();
        for child in &node.children {
            write_markdown(child, &mut inner, state);
        }
        let trimmed = inner.trim();
        if !trimmed.is_empty() {
            out.push_str("\n\n");
            out.push_str(trimmed);
        }
        return;
    }
    let block = is_block(&node.tag);
    if block {
        out.push('\n');
    }
    for child in &node.children {
        write_markdown(child, out, state);
    }
    if block {
        out.push('\n');
    }
}

pub fn markdown_to_text(markdown: &str) -> String {
    let mut out = String::new();
    for line in markdown.lines() {
        let mut line = line.trim_start();
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim_start();
        }
        let trimmed = line.trim_start_matches(['-', '*', '+']).trim_start();
        let trimmed = trimmed
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start();
        let trimmed = trimmed.trim_start_matches('.').trim_start();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        out.push_str(trimmed);
        out.push('\n');
    }
    collapse_blank_lines(&out)
}

pub fn extract_tables(html: &str) -> Vec<Table> {
    let root = html::parse(html);
    let mut out = Vec::new();
    for node in root.find_all("table") {
        let caption = node
            .find("caption")
            .map(|caption| caption.text_content().trim().to_string())
            .unwrap_or_default();
        let mut header: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<String>> = Vec::new();
        for row in node.find_all("tr") {
            let cells: Vec<String> = row
                .find_all("td")
                .into_iter()
                .chain(row.find_all("th"))
                .map(|cell| cell.text_content().trim().to_string())
                .collect();
            if cells.is_empty() {
                continue;
            }
            let is_header = row.find_all("th").into_iter().next().is_some();
            if is_header && header.is_empty() {
                header = cells;
            } else {
                rows.push(cells);
            }
        }
        out.push(Table {
            caption,
            header,
            rows,
        });
    }
    out
}

pub fn extract_json_ld(html: &str) -> Vec<serde_json::Value> {
    let root = html::parse(html);
    let mut out = Vec::new();
    for node in root.find_all("script") {
        if node
            .attr("type")
            .map(|kind| !kind.to_ascii_lowercase().contains("ld+json"))
            .unwrap_or(true)
        {
            continue;
        }
        let body = node.text_content();
        let trimmed = body.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(serde_json::Value::Array(items)) => out.extend(items),
            Ok(other) => {
                if let Some(graph) = other.get("@graph").and_then(|graph| graph.as_array()) {
                    out.extend(graph.clone());
                } else {
                    out.push(other);
                }
            }
            Err(_) => continue,
        }
    }
    out
}

pub fn extract_links(html: &str, base_url: &str) -> Vec<(String, String)> {
    let root = html::parse(html);
    let mut out = Vec::new();
    for (href, text) in root.links() {
        if href.starts_with("mailto:") || href.starts_with("javascript:") || href.starts_with('#') {
            continue;
        }
        let resolved = if href.starts_with("http://") || href.starts_with("https://") {
            href.clone()
        } else if let Ok(base) = url::Url::parse(base_url) {
            match base.join(&href) {
                Ok(joined) => joined.to_string(),
                Err(_) => continue,
            }
        } else {
            continue;
        };
        out.push((text, resolved));
    }
    out
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
            out.push('\n');
        } else {
            blank = 0;
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn first_paragraph(text: &str) -> String {
    for paragraph in text.split("\n\n") {
        let trimmed = paragraph.trim();
        if trimmed.len() >= 40 {
            return trimmed.chars().take(400).collect();
        }
    }
    text.trim().chars().take(400).collect()
}

pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

pub fn trim_to(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_read() {
        let meta = extract_meta(
            r#"<html lang="en"><head><title>The page</title>
               <meta name="description" content="A short description">
               <meta property="og:site_name" content="The Site">
               <link rel="canonical" href="https://example.com/page">
               </head><body></body></html>"#,
        );
        assert_eq!(meta.title, "The page");
        assert_eq!(meta.description, "A short description");
        assert_eq!(meta.site_name, "The Site");
        assert_eq!(meta.canonical, "https://example.com/page");
        assert_eq!(meta.language, "en");
    }

    #[test]
    fn a_page_becomes_readable_text() {
        let html = "<html><head><title>T</title></head><body><nav><a href='/'>Home</a></nav>\
                    <article><h1>Heading</h1><p>The first paragraph has a good amount of text in it.</p>\
                    <p>The second paragraph also has a reasonable amount of text for the score.</p></article>\
                    <footer>Copyright</footer></body></html>";
        let result = readable(html);
        assert!(result.text.contains("first paragraph"));
        assert!(!result.text.contains("Copyright"));
        assert_eq!(result.title, "T");
        assert!(result.word_count > 10);
    }

    #[test]
    fn a_script_is_dropped_from_the_text() {
        let text = html_to_text("<body><script>var secret=1;</script><p>Real.</p></body>");
        assert!(!text.contains("secret"));
        assert!(text.contains("Real."));
    }

    #[test]
    fn markdown_keeps_the_structure() {
        let markdown = html_to_markdown(
            "<h1>Title</h1><p>Some <strong>bold</strong> text.</p><ul><li>one</li><li>two</li></ul>\
             <a href='/x'>link</a>",
        );
        assert!(markdown.contains("# Title"));
        assert!(markdown.contains("**bold**"));
        assert!(markdown.contains("- one"));
        assert!(markdown.contains("[link](/x)"));
    }

    #[test]
    fn blank_lines_are_collapsed() {
        let text = html_to_text("<body><p>a</p><p></p><p></p><p>b</p></body>");
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn an_ordered_list_is_numbered() {
        let markdown = html_to_markdown("<ol><li>first</li><li>second</li></ol>");
        assert!(markdown.contains("1. first"));
        assert!(markdown.contains("2. second"));
    }

    #[test]
    fn words_are_counted() {
        assert_eq!(count_words("one two three"), 3);
    }

    #[test]
    fn a_table_is_read_as_a_table() {
        let tables = extract_tables(
            "<table><caption>Scores</caption><tr><th>Name</th><th>Score</th></tr>\
             <tr><td>Alpha</td><td>10</td></tr><tr><td>Beta</td><td>20</td></tr></table>",
        );
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].caption, "Scores");
        assert_eq!(tables[0].header, vec!["Name", "Score"]);
        assert_eq!(tables[0].rows.len(), 2);
        assert_eq!(tables[0].rows[1][1], "20");
    }

    #[test]
    fn structured_data_is_read() {
        let blocks = extract_json_ld(
            r#"<script type="application/ld+json">{"@type":"Article","headline":"The headline"}</script>"#,
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["headline"], serde_json::json!("The headline"));
    }

    #[test]
    fn links_are_resolved() {
        let links = extract_links(
            "<a href='/a'>a</a><a href='https://x.test/b'>b</a><a href='mailto:x@y.test'>c</a>",
            "https://example.com/p",
        );
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].1, "https://example.com/a");
        assert_eq!(links[1].1, "https://x.test/b");
    }
}
