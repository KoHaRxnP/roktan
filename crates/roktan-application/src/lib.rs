//! Application use cases and outbound ports.

mod events;
mod workspace;

pub use events::{EventJournal, EventJournalEntry};
pub use workspace::{
    CreateWorkspace, CreateWorkspaceError, WorkspaceRepository, WorkspaceRepositoryError,
};
