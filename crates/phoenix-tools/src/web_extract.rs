//! Web extraction: fetch a page and reduce it to readable text.
//!
//! The search tool finds *where* something was said. The extract tool reads the page it was
//! said on. Both are bounded: a page is fetched with a timeout, its body is capped, and the
//! result is trimmed to text the model can read.
//!
//! The HTML is reduced rather than passed through. A model that reads raw markup spends its
//! context on tags, and the tags are not what the page is saying.

use std::time::Duration;

/// How long a page may take to fetch.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// The largest response body that is read.
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// The largest text that is returned.
pub const MAX_TEXT_CHARS: usize = 32 * 1024;

/// The result of an extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedPage {
    /// The page's final URL, after redirects.
    pub url: String,
    /// The page's title, when it has one.
    pub title: Option<String>,
    /// The page's readable text.
    pub text: String,
    /// Whether the text was cut at the limit.
    pub truncated: bool,
}

/// Reduce an HTML document to readable text.
///
/// The rules are deliberately simple and predictable: scripts and styles are dropped
/// entirely, block-level tags become newlines, and every other tag is dropped but its
/// surrounding text is kept.
pub fn html_to_text(html: &str) -> (String, Option<String>) {
    let title = extract_title(html);
    let mut out = String::with_capacity(html.len() / 2);
    // The tags whose content is not prose. A stack, so a nested tag inside a skipped one
    // does not end the skip early.
    let mut skip_stack: Vec<String> = Vec::new();
    let mut chars = html.chars().peekable();
    let mut pending_break = false;

    while let Some(c) = chars.next() {
        if c != '<' {
            if skip_stack.is_empty() {
                if pending_break && !out.ends_with("\n\n") {
                    out.push('\n');
                    pending_break = false;
                }
                out.push(c);
            }
            continue;
        }
        // Read the tag.
        let mut tag = String::new();
        let mut closed = false;
        for c in chars.by_ref() {
            if c == '>' {
                closed = true;
                break;
            }
            tag.push(c);
        }
        if !closed {
            break;
        }
        let tag = tag.trim();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        let is_closing = tag.starts_with('/');
        if is_closing {
            // A closing tag ends the skip it belongs to.
            if skip_stack.last().map(|open| *open == name).unwrap_or(false) {
                skip_stack.pop();
            }
            continue;
        }
        if matches!(
            name.as_str(),
            "script" | "style" | "noscript" | "svg" | "head"
        ) {
            skip_stack.push(name);
            continue;
        }
        if !skip_stack.is_empty() {
            continue;
        }
        // A block-level tag becomes a paragraph break.
        if matches!(
            name.as_str(),
            "p" | "div"
                | "br"
                | "li"
                | "tr"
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
        ) {
            pending_break = true;
        }
    }

    let text = collapse_blank_lines(&out);
    (text, title)
}

/// Collapse the runs of blank lines a reduction leaves behind.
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

/// Read the title of an HTML document.
fn extract_title(html: &str) -> Option<String> {
    let lower = html.to_lowercase();
    let start = lower.find("<title")?;
    let open = lower[start..].find('>')? + start + 1;
    let end = lower[open..].find("</title>")? + open;
    let title = html[open..end].trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

/// Trim the text to the limit.
pub fn trim_text(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_TEXT_CHARS {
        return (text.to_string(), false);
    }
    let cut: String = text.chars().take(MAX_TEXT_CHARS).collect();
    (cut, true)
}

/// Check that a URL may be fetched.
///
/// The same rules as the search tool: only `http` and `https`, and never a link-local or
/// private address. A tool that fetches a URL the operator did not name is a server-side
/// request forgery waiting to happen.
pub fn check_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("the URL must not be empty".into());
    }
    if trimmed.len() > 2048 {
        return Err("the URL is too long".into());
    }
    let rest = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else {
        return Err("the URL must start with http:// or https://".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or(authority);
    // An IPv6 authority is bracketed: `[::1]:8080`. The port is outside the brackets, so the
    // host is taken from inside them.
    let host = if let Some(inner) = host.strip_prefix('[') {
        inner.split(']').next().unwrap_or(inner)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    if host.is_empty() {
        return Err("the URL has no host".into());
    }
    let lower = host.to_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") {
        return Err("the URL points at localhost".into());
    }
    if lower == "::1" || lower.starts_with("fc") || lower.starts_with("fd") {
        return Err("the URL points at a private address".into());
    }
    // The loopback range, and the unspecified address.
    if lower.starts_with("127.") || lower == "0.0.0.0" {
        return Err("the URL points at a loopback address".into());
    }
    if lower.starts_with("10.") || lower.starts_with("192.168.") || lower.starts_with("169.254.") {
        return Err("the URL points at a private address".into());
    }
    if let Some(rest) = lower.strip_prefix("172.") {
        if let Some(second) = rest
            .split('.')
            .next()
            .and_then(|value| value.parse::<u8>().ok())
        {
            if (16..=31).contains(&second) {
                return Err("the URL points at a private address".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_becomes_readable_text() {
        let (text, title) = html_to_text(
            "<html><head><title>The page</title></head><body><h1>Heading</h1><p>First.</p><p>Second.</p></body></html>",
        );
        assert_eq!(title.as_deref(), Some("The page"));
        assert!(text.contains("Heading"));
        assert!(text.contains("First."));
        assert!(text.contains("Second."));
        assert!(!text.contains("<p>"));
    }

    #[test]
    fn a_script_is_dropped_entirely() {
        let (text, _) = html_to_text(
            "<body><script>var secret = 'do not read me';</script><p>Real text.</p></body>",
        );
        assert!(!text.contains("do not read me"));
        assert!(text.contains("Real text."));
    }

    #[test]
    fn a_style_is_dropped_entirely() {
        let (text, _) =
            html_to_text("<body><style>p { color: red }</style><p>Real text.</p></body>");
        assert!(!text.contains("color"));
        assert!(text.contains("Real text."));
    }

    #[test]
    fn the_title_is_not_part_of_the_text() {
        let (text, title) =
            html_to_text("<html><head><title>Only a title</title></head><body>x</body></html>");
        assert_eq!(title.as_deref(), Some("Only a title"));
        assert!(!text.contains("Only a title"));
    }

    #[test]
    fn a_document_without_a_title_has_none() {
        let (_, title) = html_to_text("<html><body>text</body></html>");
        assert!(title.is_none());
    }

    #[test]
    fn blank_lines_are_collapsed() {
        let (text, _) = html_to_text("<body><p>a</p><p></p><p></p><p>b</p></body>");
        assert!(!text.contains("\n\n\n"));
    }

    #[test]
    fn a_long_page_is_trimmed() {
        let long = "x".repeat(MAX_TEXT_CHARS + 100);
        let (trimmed, was_trimmed) = trim_text(&long);
        assert!(was_trimmed);
        assert_eq!(trimmed.chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn a_short_page_is_untouched() {
        let (trimmed, was_trimmed) = trim_text("short");
        assert!(!was_trimmed);
        assert_eq!(trimmed, "short");
    }

    #[test]
    fn an_https_url_is_allowed() {
        assert!(check_url("https://example.com/page").is_ok());
    }

    #[test]
    fn a_private_address_is_refused() {
        assert!(check_url("http://127.0.0.1/admin").is_err());
        assert!(check_url("http://localhost:8080/").is_err());
        assert!(check_url("http://192.168.1.1/").is_err());
        assert!(check_url("http://10.0.0.1/").is_err());
        assert!(check_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(check_url("http://[::1]/").is_err());
    }

    #[test]
    fn a_non_http_scheme_is_refused() {
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("ftp://example.com/").is_err());
        assert!(check_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn an_empty_url_is_refused() {
        assert!(check_url("   ").is_err());
    }
}
