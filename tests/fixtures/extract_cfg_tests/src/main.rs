use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use walkdir::WalkDir;

struct AcceptedModule {
    out_file: PathBuf,
    content: String,
    replacement: String,
    start: usize,
    end: usize,
}

fn main() {
    let root = fs::canonicalize(".").expect("cannot resolve cwd");
    let out = root.join("tests/cfg");
    fs::create_dir_all(&out).expect("create tests/cfg");

    let candidates: Vec<PathBuf> = WalkDir::new(root.join("crates"))
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path().extension().map_or(false, |ext| ext == "rs")
                && e.path()
                    .file_name()
                    .map_or(false, |n: &OsStr| !n.to_string_lossy().starts_with("."))
        })
        .map(|e| e.path().to_path_buf())
        .collect();

    let mut extracted = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;
    let mut skipped_empty = 0usize;

    for src in &candidates {
        let text = match fs::read_to_string(src) {
            Ok(t) => t,
            Err(_) => {
                errors += 1;
                continue;
            }
        };

        // Skip if already using path-based test module imports
        if text.contains("#[path") {
            skipped += 1;
            continue;
        }

        let modules = find_all_cfg_test_inline_modules(&text);
        if modules.is_empty() {
            skipped += 1;
            continue;
        }

        // Self-check BEFORE writing anything: an extracted module with no
        // #[test] attribute is a helper fragment, not a test module. Emitting
        // it would create a #[path] target that drops the original tests.
        let crate_dir = src
            .strip_prefix(&root)
            .expect("src not under root")
            .parent()
            .expect("rs file has parent")
            .to_path_buf();
        let out_dir = out.join(&crate_dir);
        fs::create_dir_all(&out_dir).expect("create out dir");
        let stem = src.file_stem().unwrap().to_string_lossy().to_string();
        let mut out_index = 0usize;
        let mut accepted: Vec<AcceptedModule> = Vec::new();

        for (name, body, start, end) in modules {
            if !contains_test_attr(&body) {
                skipped_empty += 1;
                continue;
            }
            let out_name = if out_index == 0 {
                format!("{}_tests.rs", stem)
            } else {
                format!("{}_tests_{}.rs", stem, out_index)
            };
            out_index += 1;
            let out_file = out_dir.join(&out_name);
            let module_header = format!(
                "// extracted from {}\n// original inline module name: {}\n\n",
                src.display(),
                name
            );
            let replacement = format!("#[path = \"{}\"]\nmod {};\n", out_file.display(), name);
            accepted.push(AcceptedModule {
                out_file,
                content: format!("{}{}\n", module_header, body),
                replacement,
                start,
                end,
            });
        }

        if accepted.is_empty() {
            skipped += 1;
            continue;
        }

        for item in &accepted {
            fs::write(&item.out_file, &item.content).expect("write extracted module");
        }
        let mut new_text = String::with_capacity(text.len() + 256 * accepted.len());
        let mut last_end = 0usize;
        for item in &accepted {
            new_text.push_str(&text[last_end..item.start]);
            new_text.push_str(&item.replacement);
            last_end = item.end;
        }
        new_text.push_str(&text[last_end..]);
        fs::write(src, &new_text).expect("rewrite src");
        extracted += accepted.len();
    }

    eprintln!(
        "done: extracted={extracted} skipped={skipped} skipped_empty={skipped_empty} errors={errors}"
    );
}

/// Byte i is `true` when it is Rust code, not part of a string/char/comment.
/// Braces and `#[cfg(test)]` inside those regions must not affect extraction.
fn code_mask(bytes: &[u8]) -> Vec<bool> {
    let mut mask = vec![true; bytes.len()];
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() {
                mask[i] = false;
                if bytes[i] == b'\n' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            mask[i] = false;
            mask[i + 1] = false;
            i += 2;
            while i < bytes.len() && depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    mask[i] = false;
                    mask[i + 1] = false;
                    depth += 1;
                    i += 2;
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    mask[i] = false;
                    mask[i + 1] = false;
                    depth -= 1;
                    i += 2;
                    continue;
                }
                mask[i] = false;
                i += 1;
            }
            continue;
        }
        if let Some((content_start, hashes)) = raw_string_open(bytes, i) {
            mask[i..content_start].fill(false);
            let mut j = content_start;
            while j < bytes.len() {
                if bytes[j] == b'"' {
                    let k = j + 1;
                    let mut closes = true;
                    for h in 0..hashes {
                        if k + h >= bytes.len() || bytes[k + h] != b'#' {
                            closes = false;
                            break;
                        }
                    }
                    if closes {
                        j = k + hashes;
                        break;
                    }
                }
                j += 1;
            }
            mask[i..j].fill(false);
            i = j;
            continue;
        }
        let string_start = if bytes[i] == b'"' {
            Some(i + 1)
        } else if (bytes[i] == b'b' || bytes[i] == b'c')
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'"'
        {
            Some(i + 2)
        } else {
            None
        };
        if let Some(start) = string_start {
            mask[i..start].fill(false);
            let mut j = start;
            while j < bytes.len() {
                if bytes[j] == b'\\' {
                    mask[j] = false;
                    if j + 1 < bytes.len() {
                        mask[j + 1] = false;
                    }
                    j += 2;
                    continue;
                }
                if bytes[j] == b'"' {
                    mask[j] = false;
                    j += 1;
                    break;
                }
                mask[j] = false;
                j += 1;
            }
            i = j;
            continue;
        }
        if bytes[i] == b'\'' {
            // `'x'` and escaped char literals; a lifetime `'a` stays code.
            if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
                mask[i..i + 3].fill(false);
                i += 3;
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < bytes.len() && bytes[j] != b'\'' {
                    j += 1;
                }
                let end = std::cmp::min(j + 1, bytes.len());
                mask[i..end].fill(false);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    mask
}

/// Returns the index just after the opening quote and the hash count.
fn raw_string_open(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut p = i;
    if p < bytes.len() && (bytes[p] == b'b' || bytes[p] == b'c') {
        p += 1;
    }
    if p >= bytes.len() || bytes[p] != b'r' {
        return None;
    }
    p += 1;
    let mut hashes = 0usize;
    while p < bytes.len() && bytes[p] == b'#' {
        hashes += 1;
        p += 1;
    }
    if p < bytes.len() && bytes[p] == b'"' {
        Some((p + 1, hashes))
    } else {
        None
    }
}

/// Find every `#[cfg(test)]` followed (after whitespace) by `mod <name> { ... }`.
fn find_all_cfg_test_inline_modules(text: &str) -> Vec<(String, String, usize, usize)> {
    let bytes = text.as_bytes();
    let mask = code_mask(bytes);
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;

    while i < len {
        if let Some(pos) = find_cfg_test(bytes, &mask, i) {
            // `#[cfg(test)]` is 12 bytes; start looking after the attribute.
            let j = skip_ws(bytes, pos + 12).unwrap_or(len);
            if j >= len || &bytes[j..std::cmp::min(j + 3, len)] != b"mod" {
                i = pos + 1;
                continue;
            }
            let after_mod = skip_ws(bytes, j + 3).unwrap_or(len);
            let id_start = after_mod;
            let id_end = read_ident(bytes, after_mod);
            if id_end <= after_mod {
                i = pos + 1;
                continue;
            }
            let name = match std::str::from_utf8(&bytes[id_start..id_end]) {
                Ok(s) => s.to_string(),
                Err(_) => return out,
            };
            let after_id = skip_ws(bytes, id_end).unwrap_or(len);
            if after_id >= len || bytes[after_id] != b'{' {
                i = pos + 1;
                continue;
            }
            if let Some((body_start, body_end)) = find_brace_block(bytes, &mask, after_id) {
                let body = std::str::from_utf8(&bytes[body_start..body_end])
                    .unwrap_or("")
                    .to_string();
                out.push((name, body, pos, body_end + 1));
                i = body_end + 1;
                continue;
            }
            i = pos + 1;
            continue;
        }
        break;
    }
    out
}

fn find_cfg_test(bytes: &[u8], mask: &[bool], start: usize) -> Option<usize> {
    let needle = b"#[cfg(test)]";
    let mut i = start;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()] == *needle && mask[i] {
            let before_ok = if i == 0 {
                true
            } else {
                !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_'
            };
            if before_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Self-check: does this extracted body contain at least one real test
/// attribute (`#[test]`, `#[tokio::test]`, `#[test(...)]`, ...)?
fn contains_test_attr(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mask = code_mask(bytes);
    let mut i = 0usize;
    while i < bytes.len() {
        if mask[i] && bytes[i] == b'#' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            let mut j = i + 2;
            let mut depth = 1usize;
            while j < bytes.len() {
                if bytes[j] == b'[' {
                    depth += 1;
                } else if bytes[j] == b']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if j < bytes.len() {
                let inner = text[i + 2..j].trim();
                if inner == "test"
                    || inner.ends_with("::test")
                    || inner.starts_with("test(")
                    || inner.contains("::test(")
                {
                    return true;
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    false
}

fn skip_ws(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len()
        && (bytes[i] == b' ' || bytes[i] == b'\n' || bytes[i] == b'\r' || bytes[i] == b'\t')
    {
        i += 1;
    }
    Some(i)
}

fn read_ident(bytes: &[u8], mut i: usize) -> usize {
    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == start {
        0
    } else {
        i
    }
}

/// Balanced brace scan that ignores braces inside strings, chars and comments.
fn find_brace_block(bytes: &[u8], mask: &[bool], open_pos: usize) -> Option<(usize, usize)> {
    if open_pos >= bytes.len() || bytes[open_pos] != b'{' {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_pos;
    while i < bytes.len() {
        if mask[i] {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open_pos + 1, i));
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../fixtures/balanced_module.rs");

    #[test]
    fn extracts_the_whole_balanced_module() {
        let modules = find_all_cfg_test_inline_modules(FIXTURE);
        assert_eq!(
            modules.len(),
            1,
            "expected exactly one inline cfg(test) module"
        );
        let (name, body, _, _) = &modules[0];
        assert_eq!(name, "tests");
        assert!(body.contains("fn second_test_is_not_truncated"));
        assert_eq!(body.matches("#[test]").count(), 2);
        assert!(contains_test_attr(body));
    }

    #[test]
    fn brace_scan_ignores_strings_chars_and_comments() {
        let src = "mod m { let s = \"}{\"; // }\n/* } */ let x = 1; }";
        let bytes = src.as_bytes();
        let mask = code_mask(bytes);
        let open = src.find('{').unwrap();
        let (start, end) = find_brace_block(bytes, &mask, open).unwrap();
        assert_eq!(
            &src[start..end],
            " let s = \"}{\"; // }\n/* } */ let x = 1; "
        );
    }

    #[test]
    fn self_check_rejects_a_module_without_test_attributes() {
        let no_tests = "#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n";
        let modules = find_all_cfg_test_inline_modules(no_tests);
        assert_eq!(modules.len(), 1);
        assert!(!contains_test_attr(&modules[0].1));
    }

    #[test]
    fn cfg_test_inside_a_string_is_not_a_module() {
        let text = "let s = \"#[cfg(test)] mod fake { #[test] fn x() {} }\";\n\
                    #[cfg(test)]\nmod real { #[test] fn y() {} }\n";
        let modules = find_all_cfg_test_inline_modules(text);
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].0, "real");
    }
}
