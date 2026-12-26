use std::collections::BTreeSet;

#[derive(Debug, Clone, Default)]
pub struct ScriptScan {
    pub named_tools: BTreeSet<String>,
    pub dynamic_calls: bool,
    pub call_count: usize,
}

impl ScriptScan {
    #[must_use]
    pub fn calls_tools(&self) -> bool {
        self.call_count > 0
    }

    #[must_use]
    pub fn names(&self, tool: &str) -> bool {
        self.named_tools.contains(tool)
    }
}

#[must_use]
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
        if start > 0
            && bytes
                .get(start - 1)
                .is_some_and(|&byte| is_ident_byte(byte))
        {
            continue;
        }
        if bytes.get(index).is_some_and(|&byte| is_ident_byte(byte)) {
            continue;
        }
        let mut cursor = skip_space(bytes, index);
        if bytes.get(cursor) != Some(&b'.') {
            continue;
        }
        cursor = skip_space(bytes, cursor + 1);
        if !code[cursor..].starts_with("call") {
            continue;
        }
        cursor = skip_space(bytes, cursor + "call".len());
        if bytes.get(cursor).is_some_and(|&byte| is_ident_byte(byte)) {
            continue;
        }
        if bytes.get(cursor) != Some(&b'(') {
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

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

fn skip_space(bytes: &[u8], mut index: usize) -> usize {
    loop {
        while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
            index += 1;
        }
        if matches!(bytes.get(index..index + 2), Some(b"//")) {
            while bytes.get(index).is_some_and(|&byte| byte != b'\n') {
                index += 1;
            }
            continue;
        }
        if matches!(bytes.get(index..index + 2), Some(b"/*")) {
            index += 2;
            while index + 1 < bytes.len() && !matches!(bytes.get(index..index + 2), Some(b"*/")) {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            continue;
        }
        return index;
    }
}

fn read_string_literal(bytes: &[u8], index: usize) -> Option<(String, usize)> {
    let quote = *bytes.get(index)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let mut cursor = index + 1;
    let mut out: Vec<u8> = Vec::new();
    while let Some(&byte) = bytes.get(cursor) {
        if byte == b'\\' {
            let next = *bytes.get(cursor + 1)?;
            if next == b'u' {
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
        let scan =
            scan_script(r#"async function run() { return await tools["call"]("fs_read", {}); }"#);
        assert!(scan.named_tools.is_empty());
    }
}
