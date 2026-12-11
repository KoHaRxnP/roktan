//! Application use cases and outbound ports.

mod events;
mod workspace;

pub use events::{
    EventJournal, EventJournalEntry, IngestEvent, IngestEventError, IngestEventResult,
};
pub use workspace::{
    CreateWorkspace, CreateWorkspaceError, WorkspaceRepository, WorkspaceRepositoryError,
};
