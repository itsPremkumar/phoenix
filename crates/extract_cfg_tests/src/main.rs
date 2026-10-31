use std::fs;
use std::path::PathBuf;
use walkdir::WalkDir;
use std::ffi::OsStr;

fn main() {
    let root = fs::canonicalize(".").expect("cannot resolve cwd");
    let out = root.join("tests/cfg");
    fs::create_dir_all(&out).expect("create tests/cfg");

    let candidates: Vec<PathBuf> = WalkDir::new(root.join("crates"))
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path().extension().map_or(false, |ext| ext == "rs")
                && e.path().file_name().map_or(false, |n: &OsStr| !n.to_string_lossy().starts_with("."))
        })
        .map(|e| e.path().to_path_buf())
        .collect();

    let mut extracted = 0usize;
    let mut skipped = 0usize;
    let mut errors = 0usize;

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

        let rel = src.strip_prefix(&root).expect("src not under root");
        let crate_dir = rel.parent().expect("rs file has parent").to_path_buf();
        let out_dir = out.join(&crate_dir);
        fs::create_dir_all(&out_dir).expect("create out dir");

        let stem = src.file_stem().unwrap().to_string_lossy().to_string();
        let mut out_index = 0usize;

        let mut new_text = String::with_capacity(text.len() + 256 * modules.len());
        let mut last_end = 0usize;

        for (name, body, start, end) in modules {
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
            fs::write(&out_file, format!("{}{}\n", module_header, body)).expect("write extracted module");

            let replacement = format!("#[path = \"{}\"]\nmod {};\n", out_file.display(), name);

            new_text.push_str(&text[last_end..start]);
            new_text.push_str(&replacement);
            last_end = end;
            extracted += 1;
        }
        new_text.push_str(&text[last_end..]);

        fs::write(src, &new_text).expect("rewrite src");
    }

    eprintln!("done: extracted={extracted} skipped={skipped} errors={errors}");
}

/// Find every `#[cfg(test)]` followed (after whitespace) by `mod <name> { <body> }`.
fn find_all_cfg_test_inline_modules(text: &str) -> Vec<(String, String, usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;

    while i < len {
        if let Some(pos) = find_cfg_test(bytes, i) {
            let j = skip_ws(bytes, pos + 11).unwrap_or(len);
            if j >= len || &bytes[j..std::cmp::min(j+3, len)] != b"mod" {
                i = pos + 1;
                continue;
            }
            let after_mod = skip_ws(bytes, j + 3).unwrap_or(len);
            let id_start = after_mod;
            let id_end = read_ident(bytes, after_mod);
            if id_end < after_mod {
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
            if let Some((body_start, body_end)) = find_brace_block(bytes, after_id) {
                let body_bytes = &bytes[body_start..body_end];
                let body = std::str::from_utf8(body_bytes).unwrap_or("").to_string();
                out.push((name, body, pos, body_end + 1));
                i = body_end + 1;
                continue;
            }
            i = pos + 1;
            continue;
        } else {
            break;
        }
    }
    out
}

fn find_cfg_test(bytes: &[u8], start: usize) -> Option<usize> {
    let needle = b"#[cfg(test)]";
    let mut i = start;
    while i + needle.len() <= bytes.len() {
        if bytes[i..i + needle.len()] == *needle {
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

fn skip_ws(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\n' || bytes[i] == b'\r' || bytes[i] == b'\t') {
        i += 1;
    }
    Some(i)
}

fn read_ident(bytes: &[u8], mut i: usize) -> usize {
    let start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == start { 0 } else { i }
}

fn find_brace_block(bytes: &[u8], open_pos: usize) -> Option<(usize, usize)> {
    if open_pos >= bytes.len() || bytes[open_pos] != b'{' {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_pos;
    while i < bytes.len() {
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
        i += 1;
    }
    None
}
