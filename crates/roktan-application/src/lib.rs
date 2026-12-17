//! Application use cases and outbound ports.

mod automation;
mod automation_checkpoint;
mod automation_runs;
mod events;
mod retry_schedule;
mod workspace;

pub use automation::{
    AutomationRepository, AutomationRepositoryError, AutomationUseCaseError, CreateAutomationRule,
    ListAutomationRules, SetAutomationEnabled,
};
pub use automation_checkpoint::{AutomationCheckpointError, AutomationCheckpointRepository};
pub use automation_runs::{
    AutomationFailureMetadata, AutomationRecoveryRecommendation, AutomationRetryPolicy,
    AutomationRetryPolicyError, AutomationRun, AutomationRunAttempt, AutomationRunRepository,
    AutomationRunRepositoryError, AutomationRunStatus,
};
pub use events::{
    EventJournal, EventJournalEntry, IngestEvent, IngestEventError, IngestEventResult,
    IngestIntegrationEvents, IngestIntegrationEventsError, IngestIntegrationEventsResult,
    IntegrationEventSource, IntegrationEventSourceError,
};
pub use retry_schedule::{
    AutomationRetrySchedule, AutomationRetryScheduleError, AutomationRetryScheduleRepository,
};
pub use workspace::{
    CreateWorkspace, CreateWorkspaceError, WorkspaceRepository, WorkspaceRepositoryError,
};
