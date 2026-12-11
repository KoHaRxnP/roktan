# Roktan

Roktan is an extensible creator platform designed around reliable local operation, clear module boundaries, and integrations with the tools creators already use.

> **Project status:** early foundation implementation. The current code establishes the Rust workspace, workspace persistence, and a durable local event journal. Product capabilities described in `docs/` are architectural plans, not claims about implemented features.

## Current foundation

- Rust workspace with separated core, domain, event-contract, application, and storage crates.
- Workspace creation use case with domain validation.
- SQLite-backed workspace repository.
- Normalized event envelope with schema version and source metadata.
- SQLite event journal with monotonic sequence numbers and checkpoint reads.
- In-process event router with best-effort fan-out after durable ingestion.
- Unit and integration tests for domain validation, persistence, and journal ordering.

## Development

Requirements: Rust 1.85 or newer.

```sh
cargo fmt --all -- --check
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

See [docs/README.md](docs/README.md) for the product and architecture documentation.
