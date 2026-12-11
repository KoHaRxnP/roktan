//! Application use cases and outbound ports.

mod workspace;

pub use workspace::{
    CreateWorkspace, CreateWorkspaceError, WorkspaceRepository, WorkspaceRepositoryError,
};
