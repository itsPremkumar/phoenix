use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashRef {
    pub hash: String,
}

impl HashRef {
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();

        let s = if let Some(stripped) = s.strip_prefix('#') {
            stripped
        } else {
            s
        };

        let hash_str = if let Some(pipe_pos) = s.find('|') {
            &s[..pipe_pos]
        } else {
            s
        };

        let hash_str = if let Some(hash_pos) = hash_str.find('#') {
            &hash_str[hash_pos + 1..]
        } else {
            hash_str
        };

        if hash_str.len() != super::hash::HASH_LEN {
            return Err(format!(
                "Invalid hash ref '{}': a hash is exactly {} characters taken from the tag \
                 `read_file` prints with hashline=true, which puts it before the `|` on each \
                 line. Use that tag, not the source line itself (got '{}')",
                s,
                super::hash::HASH_LEN,
                hash_str
            ));
        }

        Ok(HashRef {
            hash: hash_str.to_uppercase(),
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "op")]
pub enum HashlineEditOp {
    #[serde(rename = "replace")]
    Replace {
        pos: String,
        end: Option<String>,
        lines: String,
    },

    #[serde(rename = "append")]
    Append { pos: Option<String>, lines: String },

    #[serde(rename = "prepend")]
    Prepend { pos: Option<String>, lines: String },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HashlineEditInput {
    pub path: String,

    pub edits: Vec<HashlineEditOp>,
}

#[derive(Debug, Clone)]
pub struct ResolvedEdit {
    pub op: ResolvedOp,
    pub index: usize,
}

#[derive(Debug, Clone)]
pub enum ResolvedOp {
    Replace {
        start_line: usize,
        end_line: usize,
        new_lines: Vec<String>,
    },
    Append {
        after_line: usize,
        new_lines: Vec<String>,
    },
    Prepend {
        before_line: usize,
        new_lines: Vec<String>,
    },
}
