use crate::FileMatch;
use crate::FileSearchSnapshot;
use crate::IndexedEntry;
use crate::SessionInner;
use nucleo::Matcher;
use nucleo::Nucleo;
use nucleo::Utf32String;
use std::path::PathBuf;

pub(super) fn for_query(
    inner: &SessionInner,
    nucleo: &Nucleo<IndexedEntry>,
    query: &str,
    indices_matcher: &mut Option<Matcher>,
    walk_complete: bool,
) -> Option<FileSearchSnapshot> {
    let snapshot = nucleo.snapshot();
    let pattern = snapshot.pattern().column_pattern(0);
    if pattern.atoms != nucleo.pattern.column_pattern(0).atoms {
        return None;
    }
    let limit = inner
        .limit
        .min(usize::try_from(snapshot.matched_item_count()).unwrap_or(usize::MAX));
    let matches = snapshot
        .matches()
        .iter()
        .take(limit)
        .filter_map(|match_| {
            let item = snapshot.get_item(match_.idx)?;
            let (root_idx, relative_path, match_type) = match item.data {
                IndexedEntry::Ascii {
                    root_idx,
                    match_type,
                } => {
                    let Some(Utf32String::Ascii(path)) = item.matcher_columns.first() else {
                        return None;
                    };
                    (*root_idx, path.as_ref(), *match_type)
                }
                IndexedEntry::Unicode(entry) => (
                    entry.root_idx,
                    entry.relative_path.as_ref(),
                    entry.match_type,
                ),
            };
            let indices = if let Some(indices_matcher) = indices_matcher.as_mut() {
                let mut indices = Vec::<u32>::new();
                let haystack = item.matcher_columns.first()?.slice(..);
                let _ = pattern.indices(haystack, indices_matcher, &mut indices);
                indices.sort_unstable();
                indices.dedup();
                Some(indices)
            } else {
                None
            };
            Some(FileMatch {
                score: match_.score,
                path: PathBuf::from(relative_path),
                match_type,
                root: inner.search_directories.get(root_idx)?.clone(),
                indices,
            })
        })
        .collect();
    Some(FileSearchSnapshot {
        query: query.to_string(),
        matches,
        total_match_count: usize::try_from(snapshot.matched_item_count()).unwrap_or(usize::MAX),
        scanned_file_count: usize::try_from(snapshot.item_count()).unwrap_or(usize::MAX),
        walk_complete,
    })
}
