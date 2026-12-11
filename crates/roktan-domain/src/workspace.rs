use roktan_core::Id;
use thiserror::Error;

/// A local organizational boundary for a creator's work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workspace {
    id: Id,
    name: String,
    created_at_unix_ms: i64,
    updated_at_unix_ms: i64,
}

impl Workspace {
    /// Creates a workspace after validating its name.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        created_at_unix_ms: i64,
    ) -> Result<Self, WorkspaceError> {
        let name = name.into().trim().to_owned();
        if name.is_empty() {
            return Err(WorkspaceError::EmptyName);
        }
        if name.chars().count() > 100 {
            return Err(WorkspaceError::NameTooLong);
        }
        if created_at_unix_ms < 0 {
            return Err(WorkspaceError::InvalidTimestamp);
        }

        Ok(Self {
            id,
            name,
            created_at_unix_ms,
            updated_at_unix_ms: created_at_unix_ms,
        })
    }

    #[must_use]
    pub fn id(&self) -> Id {
        self.id
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn created_at_unix_ms(&self) -> i64 {
        self.created_at_unix_ms
    }

    #[must_use]
    pub fn updated_at_unix_ms(&self) -> i64 {
        self.updated_at_unix_ms
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum WorkspaceError {
    #[error("workspace name must not be empty")]
    EmptyName,
    #[error("workspace name must contain at most 100 characters")]
    NameTooLong,
    #[error("workspace timestamp must not be negative")]
    InvalidTimestamp,
}

#[cfg(test)]
mod tests {
    use super::{Workspace, WorkspaceError};
    use roktan_core::Id;

    #[test]
    fn trims_workspace_name() {
        let workspace = Workspace::new(Id::new(), "  My Studio  ", 1).unwrap();
        assert_eq!(workspace.name(), "My Studio");
    }

    #[test]
    fn rejects_empty_workspace_name() {
        assert_eq!(
            Workspace::new(Id::new(), "   ", 1).unwrap_err(),
            WorkspaceError::EmptyName
        );
    }

    #[test]
    fn rejects_names_over_one_hundred_characters() {
        assert_eq!(
            Workspace::new(Id::new(), "a".repeat(101), 1).unwrap_err(),
            WorkspaceError::NameTooLong
        );
    }

    #[test]
    fn rejects_negative_timestamps() {
        assert_eq!(
            Workspace::new(Id::new(), "Studio", -1).unwrap_err(),
            WorkspaceError::InvalidTimestamp
        );
    }
}
