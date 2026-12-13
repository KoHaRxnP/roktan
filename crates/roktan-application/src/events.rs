use crate::workspace::WorkspaceRepositoryError;
use roktan_core::Id;
use roktan_events::{EventEnvelope, EventRouter, EventRouterError};
use thiserror::Error;

/// Durable event journal port. Implementations must preserve sequence ordering.
pub trait EventJournal: Send + Sync {
    fn append(&self, event: &EventEnvelope) -> Result<i64, WorkspaceRepositoryError>;
    fn read_after(
        &self,
        workspace_id: Id,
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

/// Pulls a batch from an integration, journals every event, then acknowledges the
/// complete batch. If any append fails, no event in that batch is acknowledged.
/// Delivery to in-process subscribers is at-least-once if a failure occurs after
/// publication but before the batch acknowledgement.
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
        let mut processed_events = Vec::with_capacity(pending.len());

        let mut event_ids = Vec::with_capacity(pending.len());
        for event in pending {
            let result = IngestEvent::new(self.journal, self.router.clone()).execute(&event)?;
            ingested += 1;
            last_sequence = Some(result.sequence());
            notified_subscribers += result.notified_subscribers();
            event_ids.push(event.id());
            processed_events.push(event);
        }

        if !event_ids.is_empty() {
            self.source
                .acknowledge_events(integration_id, &event_ids)?;
        }

        Ok(IngestIntegrationEventsResult {
            ingested,
            last_sequence,
            notified_subscribers,
            events: processed_events,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IngestIntegrationEventsResult {
    ingested: usize,
    last_sequence: Option<i64>,
    notified_subscribers: usize,
    events: Vec<EventEnvelope>,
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
    #[must_use]
    pub fn events(&self) -> &[EventEnvelope] {
        &self.events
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

#[cfg(test)]
mod tests {
    use super::*;
    use roktan_core::Id;
    use serde_json::json;
    use std::sync::Mutex;

    struct FakeJournal {
        next_sequence: Mutex<i64>,
        fail_append: bool,
        fail_after_first: bool,
    }

    impl FakeJournal {
        fn new(fail_append: bool) -> Self {
            Self {
                next_sequence: Mutex::new(0),
                fail_append,
                fail_after_first: false,
            }
        }

        fn fail_after_first() -> Self {
            Self {
                next_sequence: Mutex::new(0),
                fail_append: false,
                fail_after_first: true,
            }
        }
    }

    impl EventJournal for FakeJournal {
        fn append(&self, _: &EventEnvelope) -> Result<i64, WorkspaceRepositoryError> {
            let mut sequence = self.next_sequence.lock().unwrap();
            if self.fail_append || (self.fail_after_first && *sequence >= 1) {
                return Err(WorkspaceRepositoryError::new("append failed"));
            }
            *sequence += 1;
            Ok(*sequence)
        }

        fn read_after(
            &self,
            _: Id,
            _: i64,
            _: usize,
        ) -> Result<Vec<EventJournalEntry>, WorkspaceRepositoryError> {
            Ok(Vec::new())
        }
    }

    struct FakeSource {
        pending: Mutex<Vec<EventEnvelope>>,
        acknowledged: Mutex<Vec<Id>>,
    }

    impl FakeSource {
        fn new(events: Vec<EventEnvelope>) -> Self {
            Self {
                pending: Mutex::new(events),
                acknowledged: Mutex::new(Vec::new()),
            }
        }

        fn acknowledged(&self) -> Vec<Id> {
            self.acknowledged.lock().unwrap().clone()
        }
    }

    impl IntegrationEventSource for FakeSource {
        fn pending_events(
            &self,
            _: &str,
            limit: usize,
        ) -> Result<Vec<EventEnvelope>, IntegrationEventSourceError> {
            Ok(self
                .pending
                .lock()
                .unwrap()
                .iter()
                .take(limit)
                .cloned()
                .collect())
        }

        fn acknowledge_events(
            &self,
            _: &str,
            event_ids: &[Id],
        ) -> Result<(), IntegrationEventSourceError> {
            let mut pending = self.pending.lock().unwrap();
            let mut acknowledged = self.acknowledged.lock().unwrap();
            for id in event_ids {
                let index = pending
                    .iter()
                    .position(|event| event.id() == *id)
                    .ok_or_else(|| IntegrationEventSourceError::new("unknown event"))?;
                pending.remove(index);
                acknowledged.push(*id);
            }
            Ok(())
        }
    }

    fn event() -> EventEnvelope {
        EventEnvelope::new(
            Id::new(),
            Id::new(),
            "stream.started",
            1,
            42,
            "obs",
            json!({"scene": "Starting"}),
        )
        .unwrap()
    }

    #[test]
    fn ingests_and_acknowledges_only_after_journaling() {
        let event = event();
        let event_id = event.id();
        let journal = FakeJournal::new(false);
        let source = FakeSource::new(vec![event.clone()]);
        let router = EventRouter::new();
        let receiver = router.subscribe().unwrap();
        let use_case = IngestIntegrationEvents::new(&journal, &source, router);

        let result = use_case.execute("obs", 10).unwrap();

        assert_eq!(result.ingested(), 1);
        assert_eq!(result.last_sequence(), Some(1));
        assert_eq!(result.notified_subscribers(), 1);
        assert_eq!(result.events(), std::slice::from_ref(&event));
        assert_eq!(receiver.recv().unwrap(), event);
        assert_eq!(source.acknowledged(), vec![event_id]);
        assert!(source.pending.lock().unwrap().is_empty());
    }

    #[test]
    fn does_not_acknowledge_when_journal_append_fails() {
        let event = event();
        let journal = FakeJournal::new(true);
        let source = FakeSource::new(vec![event]);
        let use_case = IngestIntegrationEvents::new(&journal, &source, EventRouter::new());

        assert!(matches!(
            use_case.execute("obs", 10),
            Err(IngestIntegrationEventsError::Ingest(
                IngestEventError::Journal(_)
            ))
        ));
        assert!(source.acknowledged().is_empty());
        assert_eq!(source.pending.lock().unwrap().len(), 1);
    }

    #[test]
    fn does_not_acknowledge_any_event_when_a_later_batch_append_fails() {
        let first = event();
        let second = event();
        let journal = FakeJournal::fail_after_first();
        let source = FakeSource::new(vec![first, second]);
        let use_case = IngestIntegrationEvents::new(&journal, &source, EventRouter::new());

        assert!(matches!(
            use_case.execute("obs", 10),
            Err(IngestIntegrationEventsError::Ingest(
                IngestEventError::Journal(_)
            ))
        ));
        assert!(source.acknowledged().is_empty());
        assert_eq!(source.pending.lock().unwrap().len(), 2);
    }

    #[test]
    fn rejects_invalid_batch_limit_before_reading_source() {
        let journal = FakeJournal::new(false);
        let source = FakeSource::new(Vec::new());
        let use_case = IngestIntegrationEvents::new(&journal, &source, EventRouter::new());

        assert!(matches!(
            use_case.execute("obs", 0),
            Err(IngestIntegrationEventsError::InvalidLimit)
        ));
        assert!(source.acknowledged().is_empty());
    }
}
