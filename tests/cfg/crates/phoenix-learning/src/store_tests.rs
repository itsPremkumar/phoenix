// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\store.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_missing_file_is_an_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        assert!(store.read(StoreTarget::Memory).unwrap().is_empty());
    }

    #[test]
    fn an_entry_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("the release script"))
            .unwrap();
        let entries = store.read(StoreTarget::Memory).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].content, "the release script");
    }

    #[test]
    fn the_two_targets_are_separate_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("a note"))
            .unwrap();
        store
            .append(StoreTarget::User, &MemoryEntry::new("a preference"))
            .unwrap();
        assert_eq!(store.read(StoreTarget::Memory).unwrap().len(), 1);
        assert_eq!(store.read(StoreTarget::User).unwrap().len(), 1);
        assert!(dir.path().join(MEMORY_FILE).is_file());
        assert!(dir.path().join(USER_FILE).is_file());
    }

    #[test]
    fn an_entry_is_replaced_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("old fact"))
            .unwrap();
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("other"))
            .unwrap();
        store
            .replace(StoreTarget::Memory, "old fact", "new fact")
            .unwrap();
        let entries = store.read(StoreTarget::Memory).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].content, "new fact");
    }

    #[test]
    fn an_entry_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("old fact"))
            .unwrap();
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("other"))
            .unwrap();
        store.remove(StoreTarget::Memory, "old fact").unwrap();
        let entries = store.read(StoreTarget::Memory).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].content, "other");
    }

    #[test]
    fn removing_a_missing_entry_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        assert!(matches!(
            store.remove(StoreTarget::Memory, "nope"),
            Err(MemoryStoreError::NotFound)
        ));
    }

    #[test]
    fn the_character_cap_is_enforced_on_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        let long = "x".repeat(DEFAULT_USER_CHAR_LIMIT + 100);
        let error = store
            .append(StoreTarget::User, &MemoryEntry::new(long))
            .unwrap_err();
        assert!(matches!(error, MemoryStoreError::Full(_)));
        // Nothing was written.
        assert!(store.read(StoreTarget::User).unwrap().is_empty());
    }

    #[test]
    fn the_render_fences_the_block_and_labels_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(StoreTarget::Memory, &MemoryEntry::new("the release script"))
            .unwrap();
        let rendered = store.render(StoreTarget::Memory).unwrap();
        assert!(rendered.contains("<memory-context source=\"MEMORY.md\">"));
        assert!(rendered.contains("not new user input"));
        assert!(rendered.contains("the release script"));
    }

    #[test]
    fn a_duplicate_entry_is_rendered_once() {
        let entries = vec![
            MemoryEntry::new("same"),
            MemoryEntry::new("same"),
            MemoryEntry::new("other"),
        ];
        let rendered = render_entries(StoreTarget::Memory, &entries);
        assert_eq!(rendered.matches("same").count(), 1);
        assert!(rendered.contains("other"));
    }

    #[test]
    fn an_empty_store_renders_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        assert!(store.render(StoreTarget::Memory).unwrap().is_empty());
    }

    #[test]
    fn a_multiline_entry_survives_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = MemoryStore::new(dir.path());
        store
            .append(
                StoreTarget::Memory,
                &MemoryEntry::new("first line\nsecond line"),
            )
            .unwrap();
        let entries = store.read(StoreTarget::Memory).unwrap();
        assert_eq!(entries[0].content, "first line\nsecond line");
    }

    #[test]
    fn a_byte_order_mark_is_tolerated() {
        let entries = parse_entries("\u{feff}§\nhello\n");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].content, "hello");
    }
