//! A live probe of the keyless web stack.
//!
//! Run it with `cargo run -p phoenix-web --example live_probe -- "a query"`.
//!
//! It searches with the whole chain, reads the first result, and prints what it found.
//! It is a probe, not a test: the answers depend on the network, so it is not part of
//! the test suite.

use phoenix_web::{LiveWeb, SearchMode, SearchOptions, WebOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let query = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "rust programming language".to_string());
    let web = LiveWeb::new(WebOptions::default())?;

    println!("== search: {query}");
    let mut options = SearchOptions {
        limit: 6,
        mode: SearchMode::Standard,
        ..SearchOptions::default()
    };
    if let Ok(kind) = std::env::var("PHOENIX_SEARCH_KIND") {
        options.kind = phoenix_web::ProviderKind::parse(&kind);
    }
    if let Ok(provider) = std::env::var("PHOENIX_SEARCH_PROVIDER") {
        options.providers = phoenix_web::ProviderId::parse(&provider).map(|id| vec![id]);
    }
    let report = web.search(&query, Some(options)).await;
    println!("providers that answered: {:?}", report.providers);
    for (id, reason) in &report.failures {
        println!("  {} failed: {reason}", id.as_str());
    }
    for hit in &report.hits {
        println!(
            "  [{}] {}\n      {}\n      {}",
            hit.provider.as_str(),
            hit.title,
            hit.url,
            hit.snippet
        );
    }

    if let Some(first) = report.hits.first() {
        println!("\n== read: {}", first.url);
        match web.read(&first.url).await {
            Ok(page) => {
                println!("  method: {}", page.method.as_str());
                println!("  title:  {}", page.title);
                println!("  words:  {}", page.word_count());
                let head: String = page.text.chars().take(400).collect();
                println!("  text:   {head}");
            }
            Err(error) => println!("  could not read the page: {error}"),
        }
    }
    Ok(())
}
