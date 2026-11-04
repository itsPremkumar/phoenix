//! The web's own archives.
//!
//! A page that is gone is not lost: the Internet Archive keeps a copy of almost
//! everything, and the Common Crawl keeps a copy of the parts of the web that the
//! archive missed. Both are free, both are open, and both answer to a plain HTTP
//! request.
//!
//! These are the sources a research tool reaches for when the live page cannot be read:
//! a page that 404s, a page that has changed, a page that was published once and taken
//! down.

use std::io::Read;

use serde_json::Value;

use crate::http::{encode_query_value, WebClient};

/// One snapshot in an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The archived URL.
    pub url: String,
    /// The timestamp of the snapshot, as the archive wrote it.
    pub timestamp: String,
    /// The media type of the snapshot.
    pub mime_type: String,
    /// The HTTP status the snapshot was taken with.
    pub status: String,
    /// The size of the snapshot, in bytes.
    pub length: String,
}

impl Snapshot {
    /// The URL of the snapshot, with the archive's timestamp.
    pub fn wayback_url(&self) -> String {
        if self.timestamp.is_empty() {
            return self.url.clone();
        }
        // The `id_` modifier returns the original bytes, without the archive's toolbar.
        format!(
            "https://web.archive.org/web/{}id_/{}",
            self.timestamp, self.url
        )
    }
}

/// The result of an archive search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchiveIndex {
    /// The snapshots the archive holds.
    pub snapshots: Vec<Snapshot>,
}

/// Look a URL up in the Internet Archive.
///
/// The CDX index is queried with a `collapse` so the answer is one row per distinct
/// page rather than one row per capture.
pub async fn wayback_index(
    client: &WebClient,
    pattern: &str,
    limit: usize,
) -> Result<ArchiveIndex, String> {
    let url = format!(
        "https://web.archive.org/cdx/search/cdx?url={}&output=json&filter=statuscode:200&collapse=urlkey&limit={}",
        encode_query_value(pattern),
        limit.clamp(1, 200)
    );
    let body = client
        .get(&url)
        .await
        .map_err(|error| error.to_string())?
        .text();
    let parsed: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let Some(rows) = parsed.as_array() else {
        return Ok(ArchiveIndex::default());
    };
    // The first row is the header.
    let mut snapshots = Vec::new();
    for row in rows.iter().skip(1) {
        let Some(cells) = row.as_array() else {
            continue;
        };
        let cell = |index: usize| -> String {
            cells
                .get(index)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        snapshots.push(Snapshot {
            url: cell(2),
            timestamp: cell(1),
            mime_type: cell(3),
            status: cell(4),
            length: cell(6),
        });
    }
    Ok(ArchiveIndex { snapshots })
}

/// The nearest snapshot of a URL, if the archive has one.
pub async fn wayback_nearest(client: &WebClient, url: &str) -> Result<Option<Snapshot>, String> {
    let endpoint = format!(
        "https://archive.org/wayback/available?url={}",
        encode_query_value(url)
    );
    let body = client
        .get(&endpoint)
        .await
        .map_err(|error| error.to_string())?
        .text();
    let parsed: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let Some(closest) = parsed
        .get("archived_snapshots")
        .and_then(|snapshots| snapshots.get("closest"))
    else {
        return Ok(None);
    };
    if closest.get("available").and_then(Value::as_bool) != Some(true) {
        return Ok(None);
    }
    Ok(Some(Snapshot {
        url: closest
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or(url)
            .to_string(),
        timestamp: closest
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        mime_type: "text/html".into(),
        status: "200".into(),
        length: String::new(),
    }))
}

/// The newest Common Crawl collection.
pub async fn common_crawl_collection(client: &WebClient) -> Result<String, String> {
    let body = client
        .get("https://index.commoncrawl.org/collinfo.json")
        .await
        .map_err(|error| error.to_string())?
        .text();
    let parsed: Value = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let Some(items) = parsed.as_array() else {
        return Err("the collection list is not a list".into());
    };
    items
        .iter()
        .filter_map(|item| item.get("id").and_then(Value::as_str))
        .map(|id| id.to_string())
        .next()
        .ok_or_else(|| "the collection list is empty".to_string())
}

/// One record in the Common Crawl index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawlRecord {
    /// The page's URL.
    pub url: String,
    /// The WARC file the record lives in.
    pub filename: String,
    /// The offset of the record in the file.
    pub offset: String,
    /// The length of the record.
    pub length: String,
    /// The media type of the record.
    pub mime_type: String,
    /// The HTTP status of the record.
    pub status: String,
}

impl CrawlRecord {
    /// The range request that reads this record.
    pub fn range(&self) -> Option<(u64, u64)> {
        let start: u64 = self.offset.parse().ok()?;
        let length: u64 = self.length.parse().ok()?;
        Some((start, start + length.saturating_sub(1)))
    }
}

/// Look a URL up in the Common Crawl index.
pub async fn common_crawl_index(
    client: &WebClient,
    collection: &str,
    pattern: &str,
    limit: usize,
) -> Result<Vec<CrawlRecord>, String> {
    let url = format!(
        "https://index.commoncrawl.org/{collection}-index?url={}&output=json&matchType=domain&filter=status:200",
        encode_query_value(pattern)
    );
    let body = client
        .get(&url)
        .await
        .map_err(|error| error.to_string())?
        .text();
    let mut records = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        records.push(CrawlRecord {
            url: value
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            filename: value
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            offset: value
                .get("offset")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            length: value
                .get("length")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            mime_type: value
                .get("mime")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            status: value
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        });
        if records.len() >= limit.clamp(1, 100) {
            break;
        }
    }
    Ok(records)
}

/// Read the page a Common Crawl record points at.
///
/// The record is a range of a gzipped WARC file: a header block, the HTTP response
/// headers, and then the page.
pub async fn common_crawl_page(client: &WebClient, record: &CrawlRecord) -> Result<String, String> {
    let Some((start, end)) = record.range() else {
        return Err("the record has no usable offset".into());
    };
    let url = format!("https://data.commoncrawl.org/{}", record.filename);
    let response = client
        .get_with_headers(&url, &[("Range", &format!("bytes={start}-{end}"))])
        .await
        .map_err(|error| error.to_string())?;
    let mut decoder = flate2::read::GzDecoder::new(&response.body[..]);
    let mut warc = String::new();
    decoder
        .read_to_string(&mut warc)
        .map_err(|error| error.to_string())?;
    Ok(strip_warc_headers(&warc))
}

/// Remove the WARC and HTTP headers from a record, leaving the body.
pub fn strip_warc_headers(record: &str) -> String {
    let Some(body_start) = record.find("\r\n\r\n") else {
        return record.to_string();
    };
    let after_first = &record[body_start + 4..];
    // The HTTP headers follow the WARC headers.
    match after_first.find("\r\n\r\n") {
        Some(offset) => after_first[offset + 4..].to_string(),
        None => after_first.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warc_header_is_stripped() {
        let record = "WARC/1.0\r\nWARC-Type: response\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html>body</html>";
        assert_eq!(strip_warc_headers(record), "<html>body</html>");
    }

    #[test]
    fn a_range_is_computed() {
        let record = CrawlRecord {
            url: "https://example.com".into(),
            filename: "crawl-data/x.warc.gz".into(),
            offset: "100".into(),
            length: "50".into(),
            mime_type: "text/html".into(),
            status: "200".into(),
        };
        assert_eq!(record.range(), Some((100, 149)));
    }
}
