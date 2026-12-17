use roktan_core::Id;
use thiserror::Error;

/// A durable retry that remains pending across application restarts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutomationRetrySchedule {
    run_id: Id,
    workspace_id: Id,
    due_at_unix_ms: i64,
    next_attempt_number: u32,
    created_at_unix_ms: i64,
}

impl AutomationRetrySchedule {
    pub fn new(
        run_id: Id,
        workspace_id: Id,
        due_at_unix_ms: i64,
        next_attempt_number: u32,
        created_at_unix_ms: i64,
    ) -> Result<Self, AutomationRetryScheduleError> {
        if due_at_unix_ms < 0 || created_at_unix_ms < 0 || next_attempt_number < 2 {
            return Err(AutomationRetryScheduleError::new("invalid retry schedule"));
        }
        Ok(Self {
            run_id,
            workspace_id,
            due_at_unix_ms,
            next_attempt_number,
            created_at_unix_ms,
        })
    }

    #[must_use]
    pub fn run_id(&self) -> Id {
        self.run_id
    }
    #[must_use]
    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }
    #[must_use]
    pub fn due_at_unix_ms(&self) -> i64 {
        self.due_at_unix_ms
    }
    #[must_use]
    pub fn next_attempt_number(&self) -> u32 {
        self.next_attempt_number
    }
    #[must_use]
    pub fn created_at_unix_ms(&self) -> i64 {
        self.created_at_unix_ms
    }
}

/// Persistence port for schedules that must survive process restarts.
pub trait AutomationRetryScheduleRepository: Send + Sync {
    fn schedule(
        &self,
        schedule: &AutomationRetrySchedule,
    ) -> Result<(), AutomationRetryScheduleError>;
    fn list_due(
        &self,
        workspace_id: Id,
        now_unix_ms: i64,
        limit: usize,
    ) -> Result<Vec<AutomationRetrySchedule>, AutomationRetryScheduleError>;
    fn remove(
        &self,
        workspace_id: Id,
        run_id: Id,
    ) -> Result<bool, AutomationRetryScheduleError>;
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{message}")]
pub struct AutomationRetryScheduleError {
    message: String,
}

impl AutomationRetryScheduleError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
