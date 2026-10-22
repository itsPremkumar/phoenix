//! The static read of a program.
//!
//! The read answers one question: *which tools does this program name?* It is not the
//! authorization. A program's calls are authorized by the host, one call at a time, every
//! time the program makes one. The read exists so that the host can tell the difference
//! between a program that names its tools in plain sight — which an operator can read and
//! approve — and one that computes the name at run time, which no approval can honestly
//! cover.
//!
//! The read is deliberately a plain text scan rather than a parser. It never *misses* a
//! call in a way that matters, because a name it does not recognise simply earns no
//! approval, and an unrecognised name still has to pass the host's own policy when the
//! program calls it.

use std::collections::BTreeSet;

/// What a program names.
#[derive(Debug, Clone, Default)]
pub struct ScriptScan {
    /// The tool names the program writes as string literals.
    pub named_tools: BTreeSet<String>,
    /// Whether the program takes a tool's name from something other than a literal.
    pub dynamic_calls: bool,
    /// How many tool calls the program makes.
    pub call_count: usize,
}

impl ScriptScan {
    /// Whether the program reaches any tool.
    pub fn calls_tools(&self) -> bool {
        self.call_count > 0
    }

    /// Whether the program names exactly this tool.
    pub fn names(&self, tool: &str) -> bool {
        self.named_tools.contains(tool)
    }
}

/// Read the tool calls out of a program.
pub fn scan_script(code: &str) -> ScriptScan {
    let bytes = code.as_bytes();
    let mut scan = ScriptScan::default();
    let mut index = 0usize;
    while index < bytes.len() {
        let Some(offset) = code[index..].find("tools") else {
            break;
        };
        let start = index + offset;
        index = start + "tools".len();
        // `tools` must be the whole identifier: `mytools` is something else.
        if start > 0 && is_ident_byte(bytes[start - 1]) {
            continue;
        }
        if index < bytes.len() && is_ident_byte(bytes[index]) {
            continue;
        }
        let mut cursor = skip_space(bytes, index);
        if cursor >= bytes.len() || bytes[cursor] != b'.' {
            // A plain mention of the object, such as `typeof tools`. Not a call.
            continue;
        }
        cursor = skip_space(bytes, cursor + 1);
        if !code[cursor..].starts_with("call") {
            continue;
        }
        cursor = skip_space(bytes, cursor + "call".len());
        if cursor < bytes.len() && is_ident_byte(bytes[cursor]) {
            continue;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'(' {
            // The function itself was taken, not called: `const call = tools.call`.
            scan.dynamic_calls = true;
            scan.call_count += 1;
            continue;
        }
        cursor = skip_space(bytes, cursor + 1);
        scan.call_count += 1;
        match read_string_literal(bytes, cursor) {
            Some((name, _)) if !name.is_empty() => {
                scan.named_tools.insert(name);
            }
            _ => scan.dynamic_calls = true,
        }
    }
    scan
}

/// Whether a byte can be part of a JavaScript identifier.
fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

/// Skip whitespace and comments.
fn skip_space(bytes: &[u8], mut index: usize) -> usize {
    loop {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index + 1 < bytes.len() && bytes[index] == b'/' && bytes[index + 1] == b'/' {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if index + 1 < bytes.len() && bytes[index] == b'/' && bytes[index + 1] == b'*' {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            continue;
        }
        return index;
    }
}

/// Read a single- or double-quoted string literal.
fn read_string_literal(bytes: &[u8], index: usize) -> Option<(String, usize)> {
    let quote = *bytes.get(index)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let mut cursor = index + 1;
    let mut out: Vec<u8> = Vec::new();
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'\\' {
            let next = *bytes.get(cursor + 1)?;
            if next == b'u' {
                // A unicode escape names the same characters the runtime will see, so it
                // has to be decoded here too: a name the scan cannot read is a name the
                // scan would refuse to authorize.
                let escape = bytes.get(cursor + 2..cursor + 6)?;
                let code = u32::from_str_radix(std::str::from_utf8(escape).ok()?, 16).ok()?;
                let character = char::from_u32(code)?;
                let mut encoded = [0u8; 4];
                out.extend_from_slice(character.encode_utf8(&mut encoded).as_bytes());
                cursor += 6;
                continue;
            }
            out.push(match next {
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                b'0' => 0,
                other => other,
            });
            cursor += 2;
            continue;
        }
        if byte == quote {
            return Some((String::from_utf8_lossy(&out).into_owned(), cursor + 1));
        }
        if byte == b'\n' {
            return None;
        }
        out.push(byte);
        cursor += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_call_is_read() {
        let scan = scan_script(
            r#"async function run() { return await tools.call("fs_read", { path: "a" }); }"#,
        );
        assert!(scan.names("fs_read"));
        assert!(!scan.dynamic_calls);
        assert_eq!(scan.call_count, 1);
    }

    #[test]
    fn every_call_is_counted() {
        let scan = scan_script(
            r#"async function run() {
                const a = await tools.call("fs_read", {});
                const b = await Promise.all([tools.call("fs_read", {}), tools.call('fs_grep', {})]);
                return [a, b];
            }"#,
        );
        assert_eq!(scan.call_count, 3);
        assert!(scan.names("fs_read"));
        assert!(scan.names("fs_grep"));
    }

    #[test]
    fn a_computed_name_is_dynamic() {
        let scan = scan_script("async function run() { return await tools.call(name, {}); }");
        assert!(scan.dynamic_calls);
        assert!(scan.named_tools.is_empty());
        assert_eq!(scan.call_count, 1);
    }

    #[test]
    fn a_taken_function_reference_is_dynamic() {
        let scan = scan_script("async function run() { const call = tools.call; }");
        assert!(scan.dynamic_calls);
    }

    #[test]
    fn a_mention_is_not_a_call() {
        let scan = scan_script("async function run() { return typeof tools; }");
        assert!(!scan.calls_tools());
        assert!(!scan.dynamic_calls);
    }

    #[test]
    fn an_unrelated_identifier_is_ignored() {
        let scan = scan_script("async function run() { return mytools.call('x'); }");
        assert!(!scan.calls_tools());
        let scan = scan_script("async function run() { return tools.callable(); }");
        assert!(!scan.calls_tools());
    }

    #[test]
    fn spacing_and_comments_do_not_hide_a_call() {
        let scan = scan_script(
            "async function run() { return await tools /* here */ . call ( 'fs_read' , {} ); }",
        );
        assert!(scan.names("fs_read"));
        assert_eq!(scan.call_count, 1);
    }

    #[test]
    fn an_escaped_literal_is_read() {
        let scan =
            scan_script(r#"async function run() { return await tools.call("fs\u005fread", {}); }"#);
        assert!(scan.names("fs_read"));
    }

    #[test]
    fn a_computed_property_is_not_read() {
        // The name is not visible to the read, so it earns no approval. The host still
        // checks the call when the program makes it.
        let scan =
            scan_script(r#"async function run() { return await tools["call"]("fs_read", {}); }"#);
        assert!(scan.named_tools.is_empty());
    }
}
