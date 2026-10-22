//! RSS, Atom and JSON feed parsing.
//!
//! The search engines that publish machine formats publish them precisely so that a
//! program can read them without scraping a page, and the feed format is the same
//! everywhere: a title, a link, a summary and a date. The parser here reads the four
//! shapes that matter — RSS 2.0, RSS 1.0, Atom and JSON Feed — and ignores the rest.

use quick_xml::events::Event;
use quick_xml::Reader;

/// One entry in a feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedEntry {
    /// The entry's title.
    pub title: String,
    /// The entry's link.
    pub link: String,
    /// The entry's summary or description.
    pub summary: String,
    /// The entry's full content, when the feed carries it.
    pub content: String,
    /// The entry's author.
    pub author: String,
    /// The entry's publication date, as the feed wrote it.
    pub published: String,
    /// The entry's stable identifier.
    pub identifier: String,
}

impl FeedEntry {
    /// The best text the entry offers.
    pub fn text(&self) -> &str {
        if !self.summary.trim().is_empty() {
            &self.summary
        } else {
            &self.content
        }
    }
}

/// A parsed feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    /// The feed's title.
    pub title: String,
    /// The feed's description.
    pub description: String,
    /// The feed's home page.
    pub link: String,
    /// The entries, in the order the feed listed them.
    pub entries: Vec<FeedEntry>,
}

/// Parse a feed from bytes.
///
/// The format is detected from the content, so a caller does not have to know whether the
/// server answered with RSS or Atom. A document that is neither is an error rather than
/// an empty feed, so a caller can tell "this is not a feed" from "this feed is empty".
pub fn parse(bytes: &[u8]) -> Result<Feed, String> {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        return parse_json_feed(&text);
    }
    if trimmed.starts_with('<') {
        return parse_xml_feed(&text);
    }
    Err("the document is neither XML nor JSON".into())
}

/// Parse a JSON Feed.
fn parse_json_feed(text: &str) -> Result<Feed, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut feed = Feed {
        title: string_at(&value, &["title"]),
        description: string_at(&value, &["description", "summary"]),
        link: string_at(&value, &["home_page_url"]),
        entries: Vec::new(),
    };
    let Some(items) = value.get("items").and_then(serde_json::Value::as_array) else {
        return Ok(feed);
    };
    for item in items {
        feed.entries.push(FeedEntry {
            title: first_string(item, &["title"]),
            link: first_string(item, &["url", "external_url"]),
            summary: first_string(item, &["summary", "content_text"]),
            content: first_string(item, &["content_html", "content_text"]),
            author: first_string(item, &["author", "authors.0.name"]),
            published: first_string(item, &["date_published", "date_modified"]),
            identifier: first_string(item, &["id"]),
        });
    }
    Ok(feed)
}

/// Read the first of several alternative keys.
fn first_string(value: &serde_json::Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(text) = value.get(*key).and_then(serde_json::Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    String::new()
}

/// Read a string at a path of keys.
fn string_at(value: &serde_json::Value, path: &[&str]) -> String {
    let mut current = value;
    for key in path {
        match current.get(*key) {
            Some(next) => current = next,
            None => return String::new(),
        }
    }
    current.as_str().unwrap_or_default().to_string()
}

/// Parse an XML feed: RSS 2.0, RSS 1.0 or Atom.
fn parse_xml_feed(text: &str) -> Result<Feed, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(true);
    reader.config_mut().check_end_names = false;

    let mut feed = Feed::default();
    let mut entries: Vec<FeedEntry> = Vec::new();
    let mut current: Option<FeedEntry> = None;
    let mut in_entry = false;
    let mut text_buffer = String::new();
    let mut capturing = false;
    let mut root_seen = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                if !root_seen {
                    root_seen = true;
                    // Only the feed formats are feeds. An HTML page that happens to be
                    // well-formed XML is not a feed, and a caller has to be able to tell.
                    if !matches!(name.as_str(), "rss" | "feed" | "rdf" | "channel") {
                        return Err(format!("the document is a `{name}`, not a feed"));
                    }
                }
                text_buffer.clear();
                capturing = is_text_element(&name);
                if name == "item" || name == "entry" {
                    in_entry = true;
                    current = Some(FeedEntry::default());
                }
            }
            Ok(Event::Empty(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                if in_entry {
                    if let Some(entry) = current.as_mut() {
                        apply_empty(entry, &name, &event);
                    }
                }
            }
            Ok(Event::Text(event)) => {
                if capturing {
                    text_buffer
                        .push_str(&quick_xml::escape::unescape(event.as_ref()).unwrap_or_default());
                }
            }
            Ok(Event::CData(event)) => {
                if capturing {
                    text_buffer.push_str(event.as_ref());
                }
            }
            Ok(Event::End(event)) => {
                let name = crate::xml::local_name(event.name().as_ref());
                let value = std::mem::take(&mut text_buffer);
                if in_entry {
                    if let Some(entry) = current.as_mut() {
                        apply_text(entry, &name, &value);
                    }
                } else {
                    match name.as_str() {
                        "title" => {
                            if feed.title.is_empty() {
                                feed.title = value.trim().to_string();
                            }
                        }
                        "description" | "subtitle" => {
                            if feed.description.is_empty() {
                                feed.description = value.trim().to_string();
                            }
                        }
                        "link" => {
                            if feed.link.is_empty() {
                                feed.link = value.trim().to_string();
                            }
                        }
                        _ => {}
                    }
                }
                if name == "item" || name == "entry" {
                    if let Some(entry) = current.take() {
                        entries.push(entry);
                    }
                    in_entry = false;
                }
                capturing = false;
            }
            Ok(Event::Eof) => break,
            Err(error) => return Err(error.to_string()),
            _ => {}
        }
    }
    feed.entries = entries;
    Ok(feed)
}

/// Whether an element's text is worth capturing.
fn is_text_element(name: &str) -> bool {
    matches!(
        name,
        "title"
            | "link"
            | "description"
            | "summary"
            | "content"
            | "encoded"
            | "author"
            | "name"
            | "pubdate"
            | "published"
            | "updated"
            | "date"
            | "guid"
            | "id"
    )
}

/// Apply a self-closing element to an entry.
fn apply_empty(entry: &mut FeedEntry, name: &str, event: &quick_xml::events::BytesStart) {
    if name != "link" {
        return;
    }
    let href = crate::xml::attribute(event, "href");
    let rel = crate::xml::attribute(event, "rel");
    let kind = crate::xml::attribute(event, "type");
    if href.is_empty() {
        return;
    }
    if rel == "alternate" || rel.is_empty() {
        if entry.link.is_empty() {
            entry.link = href;
        }
    } else if kind.contains("html") && entry.link.is_empty() {
        entry.link = href;
    }
}

/// Apply a text element to an entry.
fn apply_text(entry: &mut FeedEntry, name: &str, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    match name {
        "title" => {
            if entry.title.is_empty() {
                entry.title = value.to_string();
            }
        }
        "link" => {
            if entry.link.is_empty() {
                entry.link = value.to_string();
            }
        }
        "description" | "summary" => {
            if entry.summary.is_empty() {
                entry.summary = value.to_string();
            }
        }
        "content" | "encoded" => {
            if entry.content.is_empty() {
                entry.content = value.to_string();
            }
        }
        "author" | "name" => {
            if entry.author.is_empty() {
                entry.author = value.to_string();
            }
        }
        "pubdate" | "published" | "date" | "updated" => {
            if entry.published.is_empty() {
                entry.published = value.to_string();
            }
        }
        "guid" | "id" => {
            if entry.identifier.is_empty() {
                entry.identifier = value.to_string();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0"?>
        <rss version="2.0"><channel>
          <title>The feed</title><link>https://example.com</link><description>About</description>
          <item><title>First</title><link>https://example.com/1</link>
            <description>Summary one</description><pubDate>Mon, 01 Jan 2026 00:00:00 GMT</pubDate></item>
          <item><title>Second</title><link>https://example.com/2</link>
            <description>Summary two</description></item>
        </channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <title>The feed</title>
          <entry><title>First</title><link href="https://example.com/1"/>
            <summary>Summary one</summary><updated>2026-01-01T00:00:00Z</updated></entry>
        </feed>"#;

    #[test]
    fn an_rss_feed_is_parsed() {
        let feed = parse(RSS.as_bytes()).expect("the feed parses");
        assert_eq!(feed.title, "The feed");
        assert_eq!(feed.entries.len(), 2);
        assert_eq!(feed.entries[0].title, "First");
        assert_eq!(feed.entries[0].link, "https://example.com/1");
        assert_eq!(feed.entries[0].summary, "Summary one");
        assert_eq!(feed.entries[1].title, "Second");
    }

    #[test]
    fn an_atom_feed_is_parsed() {
        let feed = parse(ATOM.as_bytes()).expect("the feed parses");
        assert_eq!(feed.title, "The feed");
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(feed.entries[0].link, "https://example.com/1");
        assert_eq!(feed.entries[0].summary, "Summary one");
    }

    #[test]
    fn a_json_feed_is_parsed() {
        let feed = parse(
            br#"{"title":"Feed","items":[{"title":"One","url":"https://example.com/1","summary":"S"}]}"#,
        )
        .expect("the feed parses");
        assert_eq!(feed.title, "Feed");
        assert_eq!(feed.entries.len(), 1);
        assert_eq!(feed.entries[0].link, "https://example.com/1");
    }

    #[test]
    fn a_document_that_is_not_a_feed_is_an_error() {
        assert!(parse(b"<html><body>hello</body></html>").is_err());
    }
}
