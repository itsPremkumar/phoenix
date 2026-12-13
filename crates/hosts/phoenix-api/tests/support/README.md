# Shared integration-test helpers

Every helper has exactly one copy here. A test file pulls in only the helpers
it uses:

```rust
mod support {
    include!("support/request.rs");
    include!("support/cookie.rs");
}
```

`include!` is used instead of one `mod support;` module because each test file
is its own binary: helpers a binary does not use would be dead code, and the
strict `-D warnings` gate escalates that warning. Suppressing it with
`#[allow(dead_code)]` is not permitted.

Files:

- `origin.rs` - the shared CORS origin, required by `request.rs` and
  `application.rs` (the CORS configuration and the `Origin` header must agree).
- `request.rs` - request helper that sends the origin header and an optional
  session cookie.
- `request_simple.rs` - plain request helper (no origin header, no cookie).
  Kept separate from `request.rs`: the bodies are different.
- `cookie.rs` - local login helper returning the session cookie value; the
  password is a parameter because each binary keeps its own fixture constant.
- `application.rs` - composed host router for the auth-enabled tests.
- `json.rs` - reads a response body and decodes it as JSON.
