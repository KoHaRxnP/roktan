use roktan_events::EventEnvelope;
use thiserror::Error;

/// Durable event journal port. Implementations must preserve sequence ordering.
pub trait EventJournal: Send + Sync {
    fn append(&self, event: &EventEnvelope) -> Result<i64, WorkspaceRepositoryError>;
    fn read_after(
        &self,
        sequence: i64,
        limit: usize,
    ) -> Result<Vec<EventJournalEntry>, WorkspaceRepositoryError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventJournalEntry {
    sequence: i64,
    event: EventEnvelope,
}

impl EventJournalEntry {
    #[must_use]
    pub fn new(sequence: i64, event: EventEnvelope) -> Self {
        Self { sequence, event }
    }

    #[must_use]
    pub fn sequence(&self) -> i64 {
        self.sequence
    }

    #[must_use]
    pub fn event(&self) -> &EventEnvelope {
        &self.event
    }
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
