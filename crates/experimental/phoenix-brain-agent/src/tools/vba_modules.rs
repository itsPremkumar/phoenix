use calamine::Reader;
use std::io::{Read, Seek};

const MAX_MODULE_BYTES: usize = 32 * 1024;

const MAX_TOTAL_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbaModule {
    pub name: String,
    pub source: String,
}

pub fn clip(source: &str, max_bytes: usize) -> (&str, bool) {
    if source.len() <= max_bytes {
        return (source, false);
    }
    let mut end = max_bytes;
    while end > 0 && !source.is_char_boundary(end) {
        end -= 1;
    }
    (&source[..end], true)
}

pub fn render(modules: &[VbaModule]) -> String {
    if modules.is_empty() {
        return String::new();
    }

    let mut out = String::from("\n=== VBA modules ===\n");
    for module in modules {
        out.push_str(&format!("- {}\n", module.name));
    }

    let mut budget = MAX_TOTAL_BYTES;
    for module in modules {
        out.push_str(&format!("\n--- Module: {} ---\n", module.name));

        if budget == 0 {
            out.push_str("[omitted: total VBA size limit reached]\n");
            continue;
        }

        let (body, clipped) = clip(&module.source, MAX_MODULE_BYTES.min(budget));
        budget = budget.saturating_sub(body.len());
        out.push_str(body);
        if !body.ends_with('\n') {
            out.push('\n');
        }
        if clipped {
            out.push_str("[truncated]\n");
        }
    }

    out
}

pub fn extract<RS, R>(workbook: &mut R) -> Vec<VbaModule>
where
    RS: Read + Seek,
    R: Reader<RS>,
{
    let project = match workbook.vba_project() {
        Ok(Some(project)) => project,
        Ok(None) => return Vec::new(),
        Err(e) => {
            tracing::warn!("VBA project unreadable, macro source skipped: {e:?}");
            return Vec::new();
        }
    };

    let mut modules = Vec::new();
    for name in project.get_module_names() {
        match project.get_module(name) {
            Ok(source) => modules.push(VbaModule {
                name: name.to_string(),
                source,
            }),
            Err(e) => {
                tracing::warn!("VBA module {name:?} did not decompress, skipped: {e:?}");
            }
        }
    }
    modules
}

pub fn append<RS, R>(workbook: &mut R, output: &mut String)
where
    RS: Read + Seek,
    R: Reader<RS>,
{
    output.push_str(&render(&extract(workbook)));
}
