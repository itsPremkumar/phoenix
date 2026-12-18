use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ui_core::config::UiConfig;
use ui_core::copy::{CopyCatalog, CopyError};

fn copy_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/copy.toml")
}

#[test]
fn shipped_catalog_has_no_empty_values() -> Result<(), CopyError> {
    let catalog = CopyCatalog::load(&copy_path())?;
    for (key, value) in catalog.iter() {
        assert!(!value.trim().is_empty(), "copy `{key}` is empty");
    }
    Ok(())
}

#[test]
fn missing_key_is_reported_with_the_key() -> Result<(), CopyError> {
    let catalog = CopyCatalog::load(&copy_path())?;
    assert!(
        matches!(catalog.get("chat.does_not_exist"), Err(CopyError::Missing { ref key }) if key == "chat.does_not_exist")
    );
    Ok(())
}

#[test]
fn nested_tables_flatten_to_dotted_keys() -> Result<(), CopyError> {
    let catalog =
        CopyCatalog::from_toml("[chat]\nsend = \"Send\"\n[chat.menu]\nattach = \"Attach\"\n")?;
    assert_eq!(catalog.get("chat.send")?, "Send");
    assert_eq!(catalog.get("chat.menu.attach")?, "Attach");
    Ok(())
}

#[test]
fn navigation_copy_matches_the_shell_entries() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = CopyCatalog::load(&copy_path())?;
    let config = UiConfig::defaults()?;
    let catalog_ids: BTreeSet<&str> = catalog
        .iter()
        .filter_map(|(key, _)| key.strip_prefix("nav."))
        .collect();
    let navigation_ids: BTreeSet<&str> = config
        .navigation
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(catalog_ids, navigation_ids);
    Ok(())
}

#[test]
fn non_text_values_are_rejected() {
    let error = CopyCatalog::from_toml("[chat]\nsend = 1\n");
    assert!(matches!(error, Err(CopyError::Parse { .. })));
}
