use std::path::Path;

pub(crate) fn refusal_for(target: &Path, live_default_home: &Path) -> Option<String> {
    if target.parent() != Some(live_default_home) {
        return None;
    }
    Some(format!(
        "refusing to write {} from a test build: tests must run under a home override \
         (with_home_override / in_temp_home), never against the live default profile",
        target.display()
    ))
}

pub(crate) fn refuse_live_home_write(target: &Path) -> std::io::Result<()> {
    if !cfg!(test) {
        return Ok(());
    }
    match refusal_for(target, &crate::config::profile::base_opencrabs_dir()) {
        Some(reason) => Err(std::io::Error::other(reason)),
        None => Ok(()),
    }
}
