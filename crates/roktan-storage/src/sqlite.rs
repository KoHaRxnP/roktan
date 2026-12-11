use roktan_application::{WorkspaceRepository, WorkspaceRepositoryError};
use roktan_core::Id;
use roktan_domain::Workspace;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

const INITIAL_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 100),
    created_at_unix_ms INTEGER NOT NULL CHECK(created_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK(updated_at_unix_ms >= 0)
);
";

/// A SQLite-backed local store. A mutex serializes access to its connection.
pub struct SqliteStore {
    connection: Mutex<Connection>,
}

impl SqliteStore {
    /// Opens or creates a database at the supplied path and applies migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SqliteStoreError> {
        let connection = Connection::open(path)?;
        Self::from_connection(connection)
    }

    /// Creates an isolated in-memory store, useful for tests and ephemeral sessions.
    pub fn in_memory() -> Result<Self, SqliteStoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self, SqliteStoreError> {
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        connection.execute_batch(INITIAL_SCHEMA)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
}

impl WorkspaceRepository for SqliteStore {
    fn insert(&self, workspace: &Workspace) -> Result<(), WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        connection
            .execute(
                "INSERT INTO workspaces (id, name, created_at_unix_ms, updated_at_unix_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    workspace.id().to_string(),
                    workspace.name(),
                    workspace.created_at_unix_ms(),
                    workspace.updated_at_unix_ms()
                ],
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn get(&self, id: Id) -> Result<Option<Workspace>, WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let row = connection
            .query_row(
                "SELECT id, name, created_at_unix_ms FROM workspaces WHERE id = ?1",
                [id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        row.map(|(id, name, created_at)| {
            let id = Id::parse(&id)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            Workspace::new(id, name, created_at)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))
        })
        .transpose()
    }

    fn list(&self) -> Result<Vec<Workspace>, WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, created_at_unix_ms FROM workspaces
                 ORDER BY created_at_unix_ms ASC, id ASC",
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        rows.map(|row| {
            let (id, name, created_at) =
                row.map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let id = Id::parse(&id)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            Workspace::new(id, name, created_at)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))
        })
        .collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SqliteStoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

#[cfg(test)]
mod tests {
    use super::SqliteStore;
    use roktan_application::{CreateWorkspace, WorkspaceRepository};
    use roktan_core::Id;
    use roktan_domain::Workspace;

    #[test]
    fn persists_workspace_through_application_use_case() {
        let store = SqliteStore::in_memory().unwrap();
        let use_case = CreateWorkspace::new(&store);

        let created = use_case.execute("Creator Studio").unwrap();
        let loaded = store.get(created.id()).unwrap().unwrap();

        assert_eq!(loaded, created);
    }

    #[test]
    fn lists_workspaces_in_deterministic_order() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();

        store.insert(&second).unwrap();
        store.insert(&first).unwrap();

        let listed = store.list().unwrap();
        assert_eq!(listed, vec![first, second]);
    }

    #[test]
    fn returns_none_for_unknown_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        assert!(store.get(Id::new()).unwrap().is_none());
    }
}
