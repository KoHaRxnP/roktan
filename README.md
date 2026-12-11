# Roktan

Roktan is an extensible creator platform designed around reliable local operation, clear module boundaries, and integrations with the tools creators already use.

> **Project status:** early foundation implementation. The current code establishes the Rust workspace and a first local persistence vertical slice. Product capabilities described in `docs/` are architectural plans, not claims about implemented features.

## Current foundation

- Rust workspace with separated core, domain, application, and storage crates.
- Workspace creation use case with domain validation.
- SQLite-backed workspace repository and initial schema migration.
- Unit and integration tests for domain validation and persistence.

## Development

Requirements: Rust 1.85 or newer.

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

See [docs/README.md](docs/README.md) for the product and architecture documentation.
