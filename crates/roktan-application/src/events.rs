use crate::workspace::WorkspaceRepositoryError;
use roktan_core::Id;
use roktan_events::{EventEnvelope, EventRouter, EventRouterError};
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

    pub fn execute(&self, event: &EventEnvelope) -> Result<IngestEventResult, IngestEventError> {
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

/// Host-side port for reading and acknowledging events from an integration adapter.
pub trait IntegrationEventSource: Send + Sync {
    fn pending_events(
        &self,
        integration_id: &str,
        limit: usize,
    ) -> Result<Vec<EventEnvelope>, IntegrationEventSourceError>;

    fn acknowledge_events(
        &self,
        integration_id: &str,
        event_ids: &[Id],
    ) -> Result<(), IntegrationEventSourceError>;
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
#[error("{message}")]
pub struct IntegrationEventSourceError {
    message: String,
}

impl IntegrationEventSourceError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Pulls pending events from an integration, journals each event, then acknowledges it.
/// Delivery to in-process subscribers is at-least-once if a failure occurs between
/// journal append/publication and adapter acknowledgement.
pub struct IngestIntegrationEvents<'a, J, S> {
    journal: &'a J,
    source: &'a S,
    router: EventRouter,
}

impl<'a, J, S> IngestIntegrationEvents<'a, J, S>
where
    J: EventJournal,
    S: IntegrationEventSource,
{
    #[must_use]
    pub fn new(journal: &'a J, source: &'a S, router: EventRouter) -> Self {
        Self {
            journal,
            source,
            router,
        }
    }

    pub fn execute(
        &self,
        integration_id: &str,
        limit: usize,
    ) -> Result<IngestIntegrationEventsResult, IngestIntegrationEventsError> {
        if limit == 0 || limit > 1_000 {
            return Err(IngestIntegrationEventsError::InvalidLimit);
        }

        let pending = self.source.pending_events(integration_id, limit)?;
        let mut ingested = 0;
        let mut last_sequence = None;
        let mut notified_subscribers = 0;

        for event in pending {
            let result = IngestEvent::new(self.journal, self.router.clone()).execute(&event)?;
            self.source
                .acknowledge_events(integration_id, &[event.id()])?;
            ingested += 1;
            last_sequence = Some(result.sequence());
            notified_subscribers += result.notified_subscribers();
        }

        Ok(IngestIntegrationEventsResult {
            ingested,
            last_sequence,
            notified_subscribers,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IngestIntegrationEventsResult {
    ingested: usize,
    last_sequence: Option<i64>,
    notified_subscribers: usize,
}

impl IngestIntegrationEventsResult {
    #[must_use]
    pub fn ingested(&self) -> usize {
        self.ingested
    }
    #[must_use]
    pub fn last_sequence(&self) -> Option<i64> {
        self.last_sequence
    }
    #[must_use]
    pub fn notified_subscribers(&self) -> usize {
        self.notified_subscribers
    }
}

#[derive(Debug, Error)]
pub enum IngestIntegrationEventsError {
    #[error("integration event limit must be between 1 and 1000")]
    InvalidLimit,
    #[error(transparent)]
    Source(#[from] IntegrationEventSourceError),
    #[error(transparent)]
    Ingest(#[from] IngestEventError),
}
