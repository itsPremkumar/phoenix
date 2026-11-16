use std::collections::HashMap;

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

const RAW_TEXT_ELEMENTS: &[&str] = &["script", "style", "textarea", "title"];

const IMPLIED_CLOSE: &[&str] = &[
    "li", "p", "td", "th", "tr", "option", "dd", "dt", "thead", "tbody", "tfoot",
];

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub tag: String,
    pub attrs: HashMap<String, String>,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn is_text(&self) -> bool {
        self.tag.is_empty()
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(|value| value.as_str())
    }

    pub fn text_content(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        if self.is_text() {
            out.push_str(&self.text);
            return;
        }
        for child in &self.children {
            child.collect_text(out);
        }
    }

    pub fn visible_text(&self) -> String {
        let mut out = String::new();
        self.collect_visible(&mut out);
        out
    }

    fn collect_visible(&self, out: &mut String) {
        if self.is_text() {
            out.push_str(&self.text);
            return;
        }
        if matches!(
            self.tag.as_str(),
            "script" | "style" | "noscript" | "template" | "svg"
        ) {
            return;
        }
        for child in &self.children {
            child.collect_visible(out);
        }
    }

    pub fn find_all(&self, tag: &str) -> Vec<&Node> {
        let mut out = Vec::new();
        self.walk(&mut |node| {
            if node.tag == tag {
                out.push(node);
            }
        });
        out
    }

    pub fn find(&self, tag: &str) -> Option<&Node> {
        self.find_all(tag).into_iter().next()
    }

    pub fn find_any(&self, tags: &[&str]) -> Option<&Node> {
        let mut found = None;
        self.walk(&mut |node| {
            if found.is_none() && tags.contains(&node.tag.as_str()) {
                found = Some(node);
            }
        });
        found
    }

    pub fn links(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for anchor in self.find_all("a") {
            if let Some(href) = anchor.attr("href") {
                let text = anchor.text_content();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                out.push((href.to_string(), text));
            }
        }
        out
    }

    pub fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Node)) {
        visit(self);
        for child in &self.children {
            child.walk(visit);
        }
    }
}

pub const ROOT_TAG: &str = "#root";

pub fn parse(html: &str) -> Node {
    let root = Node {
        tag: ROOT_TAG.to_string(),
        ..Node::default()
    };
    let mut stack: Vec<Node> = vec![root];
    let bytes: Vec<char> = html.chars().collect();
    let mut index = 0usize;

    while index < bytes.len() {
        if bytes[index] != '<' {
            let start = index;
            while index < bytes.len() && bytes[index] != '<' {
                index += 1;
            }
            let text: String = bytes[start..index].iter().collect();
            if !text.is_empty() {
                push_text(&mut stack, &text);
            }
            continue;
        }
        if bytes.get(index + 1) == Some(&'!') {
            if bytes.get(index + 2) == Some(&'-') && bytes.get(index + 3) == Some(&'-') {
                index = skip_to(&bytes, index, "-->")
                    .map(|i| i + 3)
                    .unwrap_or(bytes.len());
            } else {
                index = skip_to(&bytes, index, ">")
                    .map(|i| i + 1)
                    .unwrap_or(bytes.len());
            }
            continue;
        }
        if bytes.get(index + 1) == Some(&'/') {
            let end = match skip_to(&bytes, index, ">") {
                Some(end) => end,
                None => break,
            };
            let name: String = bytes[index + 2..end]
                .iter()
                .collect::<String>()
                .trim()
                .to_lowercase();
            index = end + 1;
            close_tag(&mut stack, &name);
            continue;
        }
        let end = match skip_to(&bytes, index, ">") {
            Some(end) => end,
            None => break,
        };
        let raw: String = bytes[index + 1..end].iter().collect();
        index = end + 1;
        let self_closing = raw.trim_end().ends_with('/');
        let raw = raw.trim_end().trim_end_matches('/');
        let (name, attrs) = parse_tag(raw);
        if name.is_empty() {
            continue;
        }
        if RAW_TEXT_ELEMENTS.contains(&name.as_str()) {
            let closing = format!("</{name}");
            let content_end = find_case_insensitive(&bytes, index, &closing).unwrap_or(bytes.len());
            let content: String = bytes[index..content_end].iter().collect();
            index = match find_case_insensitive(&bytes, index, &closing) {
                Some(position) => {
                    match skip_to(&bytes, position, ">") {
                        Some(end) => end + 1,
                        None => bytes.len(),
                    }
                }
                None => bytes.len(),
            };
            let node = Node {
                tag: name.clone(),
                attrs,
                text: String::new(),
                children: vec![Node {
                    tag: String::new(),
                    attrs: HashMap::new(),
                    text: content,
                    children: Vec::new(),
                }],
            };
            stack
                .last_mut()
                .expect("the root is never popped")
                .children
                .push(node);
            continue;
        }
        if IMPLIED_CLOSE.contains(&name.as_str()) {
            if let Some(open) = stack.last() {
                if open.tag == name {
                    let node = stack.pop().expect("the stack is not empty");
                    stack
                        .last_mut()
                        .expect("the root is never popped")
                        .children
                        .push(node);
                }
            }
        }
        let node = Node {
            tag: name.clone(),
            attrs,
            text: String::new(),
            children: Vec::new(),
        };
        if VOID_ELEMENTS.contains(&name.as_str()) || self_closing {
            stack
                .last_mut()
                .expect("the root is never popped")
                .children
                .push(node);
        } else {
            stack.push(node);
        }
    }
    let mut root = Node {
        tag: ROOT_TAG.to_string(),
        ..Node::default()
    };
    while let Some(node) = stack.pop() {
        if node.tag == ROOT_TAG {
            root.children.extend(node.children);
        } else {
            root.children.push(node);
        }
    }
    root
}

fn push_text(stack: &mut Vec<Node>, text: &str) {
    if let Some(current) = stack.last_mut() {
        current.children.push(Node {
            tag: String::new(),
            attrs: HashMap::new(),
            text: text.to_string(),
            children: Vec::new(),
        });
    }
}

fn close_tag(stack: &mut Vec<Node>, name: &str) {
    if name.is_empty() {
        return;
    }
    let mut target = None;
    for (position, node) in stack.iter().enumerate().skip(1).rev() {
        if node.tag == name {
            target = Some(position);
            break;
        }
    }
    let Some(position) = target else {
        return;
    };
    while stack.len() > position {
        let node = stack.pop().expect("the stack is not empty");
        stack
            .last_mut()
            .expect("the root is never popped")
            .children
            .push(node);
    }
}

fn parse_tag(raw: &str) -> (String, HashMap<String, String>) {
    let mut attrs = HashMap::new();
    let mut chars = raw.chars().peekable();
    let mut name = String::new();
    while let Some(c) = chars.peek() {
        if c.is_whitespace() {
            break;
        }
        name.push(*c);
        chars.next();
    }
    let name = name.to_lowercase();
    let rest: String = chars.collect();
    for (key, value) in parse_attrs(&rest) {
        attrs.insert(key, value);
    }
    (name, attrs)
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        let mut key = String::new();
        while index < chars.len() && !chars[index].is_whitespace() && chars[index] != '=' {
            key.push(chars[index]);
            index += 1;
        }
        if key.is_empty() {
            index += 1;
            continue;
        }
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < chars.len() && chars[index] == '=' {
            index += 1;
            while index < chars.len() && chars[index].is_whitespace() {
                index += 1;
            }
            if index < chars.len() && (chars[index] == '"' || chars[index] == '\'') {
                let quote = chars[index];
                index += 1;
                while index < chars.len() && chars[index] != quote {
                    value.push(chars[index]);
                    index += 1;
                }
                index += 1;
            } else {
                while index < chars.len() && !chars[index].is_whitespace() {
                    value.push(chars[index]);
                    index += 1;
                }
            }
        }
        out.push((key.to_lowercase(), decode_entities(&value)));
    }
    out
}

fn skip_to(chars: &[char], from: usize, marker: &str) -> Option<usize> {
    let needle: Vec<char> = marker.chars().collect();
    if needle.is_empty() {
        return None;
    }
    let mut index = from;
    while index + needle.len() <= chars.len() {
        if chars[index..index + needle.len()] == needle[..] {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn find_case_insensitive(chars: &[char], from: usize, marker: &str) -> Option<usize> {
    let needle: Vec<char> = marker.to_lowercase().chars().collect();
    if needle.is_empty() {
        return None;
    }
    let mut index = from;
    while index + needle.len() <= chars.len() {
        let window: String = chars[index..index + needle.len()].iter().collect();
        if window.to_lowercase() == needle.iter().collect::<String>() {
            return Some(index);
        }
        index += 1;
    }
    None
}

pub fn decode_entities(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] != '&' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let limit = (index + 12).min(chars.len());
        let end = (index + 1..limit).find(|position| chars[*position] == ';');
        let Some(end) = end else {
            out.push('&');
            index += 1;
            continue;
        };
        let entity: String = chars[index + 1..end].iter().collect();
        if let Some(decoded) = decode_entity(&entity) {
            out.push_str(&decoded);
            index = end + 1;
        } else {
            out.push('&');
            index += 1;
        }
    }
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => return Some("&".into()),
        "lt" => return Some("<".into()),
        "gt" => return Some(">".into()),
        "quot" => return Some("\"".into()),
        "apos" => return Some("'".into()),
        "nbsp" => return Some(" ".into()),
        "hellip" => return Some("…".into()),
        "mdash" => return Some("—".into()),
        "ndash" => return Some("–".into()),
        "lsquo" => return Some("‘".into()),
        "rsquo" => return Some("’".into()),
        "ldquo" => return Some("“".into()),
        "rdquo" => return Some("”".into()),
        "copy" => return Some("©".into()),
        "reg" => return Some("®".into()),
        "trade" => return Some("™".into()),
        "deg" => return Some("°".into()),
        "euro" => return Some("€".into()),
        "pound" => return Some("£".into()),
        "middot" => return Some("·".into()),
        "bull" => return Some("•".into()),
        "times" => return Some("×".into()),
        "frac12" => return Some("½".into()),
        "frac14" => return Some("¼".into()),
        "frac34" => return Some("¾".into()),
        "laquo" => return Some("«".into()),
        "raquo" => return Some("»".into()),
        "mdash " => return Some("—".into()),
        _ => {}
    }
    if let Some(digits) = entity.strip_prefix('#') {
        let code = if let Some(hex) = digits
            .strip_prefix('x')
            .or_else(|| digits.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            digits.parse::<u32>().ok()?
        };
        return char::from_u32(code).map(|value| value.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_becomes_a_tree() {
        let root = parse("<html><body><p>Hello</p><p>World</p></body></html>");
        let paragraphs = root.find_all("p");
        assert_eq!(paragraphs.len(), 2);
        assert_eq!(paragraphs[0].text_content().trim(), "Hello");
    }

    #[test]
    fn attributes_are_lowercased_and_decoded() {
        let root = parse(r#"<a href="/x?a=1&amp;b=2" TITLE="T">link</a>"#);
        let anchor = root.find("a").expect("an anchor");
        assert_eq!(anchor.attr("href"), Some("/x?a=1&b=2"));
        assert_eq!(anchor.attr("title"), Some("T"));
    }

    #[test]
    fn a_script_is_not_visible_text() {
        let root = parse("<body><script>var secret=1;</script><p>Real</p></body>");
        let visible = root.visible_text();
        assert!(!visible.contains("secret"));
        assert!(visible.contains("Real"));
    }

    #[test]
    fn void_elements_do_not_swallow_their_siblings() {
        let root = parse("<div><img src='a.png'><span>after</span></div>");
        assert_eq!(
            root.find("span").map(|n| n.text_content()),
            Some("after".into())
        );
    }

    #[test]
    fn a_list_item_closes_the_previous_one() {
        let root = parse("<ul><li>one<li>two</ul>");
        assert_eq!(root.find_all("li").len(), 2);
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(
            decode_entities("a &amp; b &lt;c&gt; &#65; &#x42;"),
            "a & b <c> A B"
        );
        assert_eq!(decode_entities("no entities"), "no entities");
        assert_eq!(decode_entities("&unknown;"), "&unknown;");
    }

    #[test]
    fn links_are_collected() {
        let root = parse("<a href='/one'>First</a><a href='/two'>Second</a>");
        let links = root.links();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].0, "/one");
        assert_eq!(links[1].1, "Second");
    }
}
