//! Application use cases and outbound ports.

mod automation;
mod automation_runs;
mod events;
mod workspace;

pub use automation_runs::{
    AutomationRun, AutomationRunRepository, AutomationRunRepositoryError, AutomationRunStatus,
};
pub use automation::{
    AutomationRepository, AutomationRepositoryError, AutomationUseCaseError, CreateAutomationRule,
    ListAutomationRules, SetAutomationEnabled,
};
pub use events::{
    EventJournal, EventJournalEntry, IngestEvent, IngestEventError, IngestEventResult,
    IngestIntegrationEvents, IngestIntegrationEventsError, IngestIntegrationEventsResult,
    IntegrationEventSource, IntegrationEventSourceError,
};
pub use workspace::{
    CreateWorkspace, CreateWorkspaceError, WorkspaceRepository, WorkspaceRepositoryError,
};
