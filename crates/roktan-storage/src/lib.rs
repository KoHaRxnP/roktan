//! SQLite persistence adapters for local-first operation.

mod sqlite;

pub use sqlite::{SqliteStore, SqliteStoreError};
