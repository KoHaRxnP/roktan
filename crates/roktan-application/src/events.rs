use crate::workspace::WorkspaceRepositoryError;
use roktan_events::{EventEnvelope, EventRouter, EventRouterError};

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

/// Persists an event before notifying in-process consumers.
pub struct IngestEvent<'a, J> {
    journal: &'a J,
    router: EventRouter,
}

impl<'a, J> IngestEvent<'a, J>
where
    J: EventJournal,
{
    #[must_use]
    pub fn new(journal: &'a J, router: EventRouter) -> Self {
        Self { journal, router }
    }

    pub fn execute(
        &self,
        event: &EventEnvelope,
    ) -> Result<IngestEventResult, IngestEventError> {
        let sequence = self.journal.append(event)?;
        let notified_subscribers = self.router.publish(event)?;
        Ok(IngestEventResult {
            sequence,
            notified_subscribers,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IngestEventResult {
    sequence: i64,
    notified_subscribers: usize,
}

impl IngestEventResult {
    #[must_use]
    pub fn sequence(&self) -> i64 {
        self.sequence
    }

    #[must_use]
    pub fn notified_subscribers(&self) -> usize {
        self.notified_subscribers
    }
}

#[derive(Debug, Error)]
pub enum IngestEventError {
    #[error(transparent)]
    Journal(#[from] WorkspaceRepositoryError),
    #[error(transparent)]
    Router(#[from] EventRouterError),
}
