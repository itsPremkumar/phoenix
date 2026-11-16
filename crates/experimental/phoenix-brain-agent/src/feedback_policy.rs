pub fn is_recoverable_tool_failure(tool_name: &str, error: Option<&str>) -> bool {
    let Some(error) = error else {
        return false;
    };
    let e = error.to_ascii_lowercase();
    match tool_name {
        "hashline_edit" => {
            e.contains("not found")
                || e.contains("may have changed")
                || e.contains("hash")
                || e.contains("collision")
        }
        n if n.ends_with("_send") || n.ends_with("_connect") => {
            e.contains("not connected") || e.contains("connect")
        }
        "bash" => {
            crate::bash_failure::classify(error)
                == crate::bash_failure::BashFailureKind::Environmental
        }
        _ => false,
    }
}
