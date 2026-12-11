use roktan_core::Id;
use thiserror::Error;
use roktan_domain::{Workspace, WorkspaceError};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Persistence boundary implemented by an infrastructure adapter.
pub trait WorkspaceRepository: Send + Sync {
    fn insert(&self, workspace: &Workspace) -> Result<(), WorkspaceRepositoryError>;
    fn get(&self, id: Id) -> Result<Option<Workspace>, WorkspaceRepositoryError>;
    fn list(&self) -> Result<Vec<Workspace>, WorkspaceRepositoryError>;
}

impl<T> WorkspaceRepository for &T
where
    T: WorkspaceRepository + ?Sized,
{
    fn insert(&self, workspace: &Workspace) -> Result<(), WorkspaceRepositoryError> {
        (**self).insert(workspace)
    }

    fn get(&self, id: Id) -> Result<Option<Workspace>, WorkspaceRepositoryError> {
        (**self).get(id)
    }

    fn list(&self) -> Result<Vec<Workspace>, WorkspaceRepositoryError> {
        (**self).list()
    }
}

pub struct CreateWorkspace<R> {
    repository: R,
}

impl<R> CreateWorkspace<R>
where
    R: WorkspaceRepository,
{
    #[must_use]
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn execute(&self, name: impl Into<String>) -> Result<Workspace, CreateWorkspaceError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| CreateWorkspaceError::Clock)?
            .as_millis()
            .try_into()
            .map_err(|_| CreateWorkspaceError::Clock)?;

        let workspace = Workspace::new(Id::new(), name, now)?;
        self.repository.insert(&workspace)?;
        Ok(workspace)
    }
}

#[derive(Debug, Error)]
pub enum CreateWorkspaceError {
    #[error(transparent)]
    Domain(#[from] WorkspaceError),
    #[error(transparent)]
    Repository(#[from] WorkspaceRepositoryError),
    #[error("system clock is before the Unix epoch or timestamp overflowed")]
    Clock,
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{message}")]
pub struct WorkspaceRepositoryError {
    message: String,
}

impl WorkspaceRepositoryError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
