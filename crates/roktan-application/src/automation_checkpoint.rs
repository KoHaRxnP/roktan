use roktan_core::Id;
use thiserror::Error;

/// Durable per-workspace cursor for automation processing of the event journal.
pub trait AutomationCheckpointRepository: Send + Sync {
    fn load(&self, workspace_id: Id) -> Result<i64, AutomationCheckpointError>;
    fn save(&self, workspace_id: Id, sequence: i64) -> Result<(), AutomationCheckpointError>;
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
#[error("{message}")]
pub struct AutomationCheckpointError {
    message: String,
}

impl AutomationCheckpointError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
