# The keyless live web

Phoenix can reach the live web without an account, an API key or a paid plan. This
document says what it reaches, how it behaves, and what it costs.

The cost is zero. That is not a marketing line: every source in the catalogue is
reachable anonymously, and the catalogue is a first-class object
(`crates/hosts/phoenix-web/src/providers.rs`) so the claim can be checked rather than
believed.

## What is in the box

`crates/hosts/phoenix-web` is the stack. It is a crate rather than a module in
`phoenix-tools` because the stack is useful on its own: it has no dependency on the
tool registry, the policy or the model router, and it can be driven from a script, a
test or another agent.

| Piece | What it does |
|---|---|
| `search` | A chain of keyless backends, ordered by how much they can be trusted to answer, that stops as soon as it has enough results. |
| `fetch` | Reads a page: fetch it, reduce it, and only ask a reader service or start a browser when the page turns out to be a shell. |
| `extract` | The reduction itself — the page's main content, its metadata, its Markdown. |
| `crawl` | A bounded, polite crawl of one site. |
| `robots` | The `robots.txt` parser, and the rules it produces. |
| `sitemap` | Sitemap and sitemap-index parsing, with gzip. |
| `feeds` | RSS, RSS 1.0, Atom and JSON Feed. |
| `archive` | The Internet Archive and the Common Crawl, for the pages that are gone. |
| `browser` | A local headless browser over the DevTools protocol, for the pages that need JavaScript. |
| `providers` | The catalogue of every source, with its endpoint and its published limit. |
| `http` | The shared client: the URL guard, the per-host spacing, the circuit breaker, the conditional cache. |

## The search chain

There is no single free search engine, and the ones that publish a machine format
publish a *different* machine format each. So a search in Phoenix is a chain, ordered by
how much a source can be trusted to answer at all.

**Tier 0 — JSON indexes.** A community index (Mwmbl), an independent index that favours
small and technical pages (Marginalia), a small index of the older web (Wiby), and
DuckDuckGo's instant-answer API. They answer, they are fast, and they do not change
shape without notice.

**Tier 1 — vertical indexes.** The encyclopaedia (Wikipedia), the link aggregator and its
comment archive (Hacker News), the question-and-answer network (Stack Exchange), the code
hosts (GitHub, GitLab), the scholarly indexes (OpenAlex, Crossref, arXiv, Europe PMC,
Semantic Scholar). A question about a paper belongs to the paper archive.

**Tier 2 — machine feed formats.** The search engine's own RSS output (Bing), the news
aggregator's feed (Google News), the news engine's feed (Bing News), the link
aggregator's feed (Hacker News RSS), the forum's feed (Reddit RSS). An engine that
publishes a feed is telling you that the feed is the supported interface.

**Tier 3 — search engine pages.** The HTML result page (DuckDuckGo, Mojeek, Brave). This
tier is the least reliable and the most rate-limited, so it runs last. It is skipped
entirely unless the caller names a backend or asks for the `exhaustive` mode.

**Tier 4 — a self-hosted metasearch.** SearXNG, if the operator has one. A self-hosted
instance removes the rate limits the public instances impose and reaches a hundred
engines at once.

The chain stops as soon as it has enough results, so a simple question costs one round
trip rather than twenty. The result names the backends that answered and the backends
that did not.

### Ranking

A URL that several backends found comes first, and then the best single rank. Two
independent indexes agreeing on a page is a stronger signal than one index ranking it
first.

## Reading a page

A URL is not a document. The reader tries in this order:

1. **Fetch directly.** Cheapest, always available, and the only way to read a page that
   needs no rendering.
2. **Reduce locally.** A text-density score finds the main content: the amount of text
   that is not inside a link. A block of prose scores high; a navigation menu scores
   low, because all of its text is a link. The document element and the body are not
   candidates, because the navigation is long enough to win on volume alone.
3. **Ask a reader service.** When the page is a shell — a single paragraph, a script that
   fills the page, a paywall notice — a free reader service that renders the page
   elsewhere can return the article. These are shared and slow, so they are the fallback
   and not the first try.
4. **Render locally.** A headless browser on this machine reads the page as a browser
   would, with no third party involved. It is the last resort because it costs a process
   and a few seconds.

The result says which method it used, so a caller can tell a page that was read from a
page that was guessed at.

### Reading a page as data

Not every page is prose. `web_extract` takes a `format`:

| Format | What comes back |
|---|---|
| `text` (the default) | The main content as plain text. |
| `markdown` | The main content, with its headings, lists, links and code kept. |
| `tables` | The page's tables, as Markdown tables. |
| `links` | The page's links, with the text and the resolved URL. |
| `jsonld` | The structured data the page declares. |
| `meta` | The page's own metadata: title, description, canonical URL, site name, language, publication date, author and image. |

The tables and the structured data are the ones that turn a page into a dataset.

## Being a good citizen

Every source on the free web is shared infrastructure. The client in
`crates/hosts/phoenix-web/src/http.rs` is where the manners live, so no backend has to
remember them:

- **The request identifies itself.** A descriptive user agent is the default, because the
  large public APIs require one: Wikimedia answers `403` to an anonymous agent and `200`
  to a named one.
- **One host at a time.** Requests to the same host are spaced, so two tools never hit
  the same host at once.
- **A host that says no is left alone.** A host that answers `429` or a challenge page
  three times is put in a cooldown instead of being retried on every query.
- **The same page is not fetched twice.** Responses are revalidated with `ETag` and
  `Last-Modified`, and a `304` is served from the cache.
- **`robots.txt` is read before a crawl, and obeyed.** Its rules and its crawl delay are
  followed exactly.
- **A private address is never fetched.** Only `http` and `https`, and never a loopback,
  link-local or private address.

## What is dead, and what needs a key

The research that produced this catalogue tested every candidate against the live web.
These do not work and are not in the stack:

| Source | Why |
|---|---|
| `s.jina.ai` (Jina **search**) | `401` — a key is required. Jina's **reader** (`r.jina.ai`) is free at 20 requests a minute. |
| The public SearXNG instances | Every one tested answered `429` or a challenge from a shared address. Self-host it. |
| Reddit's JSON API | `403` from a datacenter address. Reddit's RSS works. |
| DBLP's API | Behind a proof-of-work challenge. |
| BASE's API | Denies the address outright. |
| Ecosia, Startpage | A firewall and a proof-of-work challenge. |
| DuckDuckGo's HTML endpoint | Works, but answers a challenge page after a handful of requests. It is in the stack at tier 3, behind a circuit breaker. |

## Configuration

```toml
[tools]
# The whole stack.
web = true
# A site may be crawled.
web_crawl = true
# The archives may be searched.
web_archive = true
# A page may be rendered in a local browser.
web_render = true
# The backends a search may use. Unset means the chain decides.
web_providers = []
# How hard a search tries: fast, standard or exhaustive.
web_search_mode = "standard"
# A self-hosted metasearch instance.
web_searxng_url = "http://localhost:8080"
# The user agent the stack identifies itself as.
web_user_agent = "phoenix/0.1 (+https://github.com/itsPremkumar/phoenix; you@example.org)"
```

Every switch is off by default. The stack reaches the network, so the operator's opt-in
is the consent.

## Using it directly

```bash
# Search the live web and read the first result.
cargo run -p phoenix-web --example live_probe -- "rust programming language"

# Search one backend.
PHOENIX_SEARCH_PROVIDER=wikipedia cargo run -p phoenix-web --example live_probe -- "rust"

# Narrow the search to one kind of source.
PHOENIX_SEARCH_KIND=academic cargo run -p phoenix-web --example live_probe -- "rust memory safety"
```

The stack is also reachable from the tools: `web_search`, `web_extract`, `web_crawl`,
`web_archive`, `web_browse` and `web_sources`. See the README for what each one does.
