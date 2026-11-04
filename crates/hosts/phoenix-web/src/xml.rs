//! Small helpers for reading XML with `quick-xml`.
//!
//! The XML the live web serves is namespaced, mixed and occasionally malformed. The
//! helpers here reduce a tag to the part that matters — the local name, without the
//! namespace — and read an attribute without the caller having to know how the parser
//! returns it.

use quick_xml::events::BytesStart;

/// The local name of a tag, without its namespace.
pub fn local_name(raw: &str) -> String {
    match raw.rsplit_once(':') {
        Some((_, local)) => local.to_lowercase(),
        None => raw.to_lowercase(),
    }
}

/// Read an attribute from a start event.
pub fn attribute(event: &BytesStart<'_>, name: &str) -> String {
    for attribute in event.attributes().flatten() {
        if local_name(attribute.key.as_ref()) == name {
            return attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .unwrap_or_default()
                .to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_namespace_is_stripped() {
        assert_eq!(local_name("atom:entry"), "entry");
        assert_eq!(local_name("Entry"), "entry");
    }
}
