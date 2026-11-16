use std::path::Path;

pub(crate) fn is_confidential(path: &Path) -> Option<&'static str> {
    let full = path.to_string_lossy().to_ascii_lowercase();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if full.contains("/.ssh/") || full.ends_with("/.ssh") {
        return Some("SSH directory");
    }
    if (name == "id_rsa"
        || name == "id_ed25519"
        || name == "id_ecdsa"
        || name == "id_dsa"
        || name.starts_with("id_"))
        && !name.ends_with(".pub")
    {
        return Some("SSH private key");
    }
    if name == "keys.toml" {
        return Some("keys.toml (provider keys and channel tokens)");
    }
    if name.starts_with(".env") {
        return Some("environment file");
    }
    if name.ends_with(".pem") || name.ends_with(".key") || name.ends_with(".pfx") {
        return Some("private key or certificate");
    }
    if full.ends_with("/etc/shadow") || full == "/etc/shadow" || full.ends_with("/etc/gshadow") {
        return Some("system password file");
    }
    if name.contains("credential") || name.contains("secret") {
        return Some("credentials file");
    }
    None
}
