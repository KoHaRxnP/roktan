//! Stable event contracts and in-process routing shared by Roktan modules.

use roktan_core::Id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{mpsc, Arc, Mutex};
use thiserror::Error;

/// A normalized event accepted by the Roktan event ingress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope {
    id: Id,
    workspace_id: Id,
    event_type: String,
    schema_version: u16,
    occurred_at_unix_ms: i64,
    source: String,
    payload: Value,
}

impl EventEnvelope {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: Id,
        workspace_id: Id,
        event_type: impl Into<String>,
        schema_version: u16,
        occurred_at_unix_ms: i64,
        source: impl Into<String>,
        payload: Value,
    ) -> Result<Self, EventValidationError> {
        let event_type = event_type.into().trim().to_owned();
        let source = source.into().trim().to_owned();

        if event_type.is_empty() || event_type.len() > 200 {
            return Err(EventValidationError::InvalidEventType);
        }
        if source.is_empty() || source.len() > 200 {
            return Err(EventValidationError::InvalidSource);
        }
        if schema_version == 0 {
            return Err(EventValidationError::InvalidSchemaVersion);
        }
        if occurred_at_unix_ms < 0 {
            return Err(EventValidationError::InvalidTimestamp);
        }

        Ok(Self {
            id,
            workspace_id,
            event_type,
            schema_version,
            occurred_at_unix_ms,
            source,
            payload,
        })
    }

    #[must_use]
    pub fn id(&self) -> Id {
        self.id
    }

    #[must_use]
    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }

    #[must_use]
    pub fn event_type(&self) -> &str {
        &self.event_type
    }

    #[must_use]
    pub fn schema_version(&self) -> u16 {
        self.schema_version
    }

    #[must_use]
    pub fn occurred_at_unix_ms(&self) -> i64 {
        self.occurred_at_unix_ms
    }

    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    #[must_use]
    pub fn payload(&self) -> &Value {
        &self.payload
    }
}

/// Best-effort in-process fan-out. The journal remains the durable source of truth.
#[derive(Clone, Default)]
pub struct EventRouter {
    subscribers: Arc<Mutex<Vec<mpsc::Sender<EventEnvelope>>>>,
}

impl EventRouter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a subscriber for future events and returns its receiving end.
    pub fn subscribe(&self) -> Result<mpsc::Receiver<EventEnvelope>, EventRouterError> {
        let (sender, receiver) = mpsc::channel();
        self.subscribers
            .lock()
            .map_err(|_| EventRouterError::LockPoisoned)?
            .push(sender);
        Ok(receiver)
    }

    /// Sends an event to active subscribers and removes disconnected consumers.
    pub fn publish(&self, event: &EventEnvelope) -> Result<usize, EventRouterError> {
        let mut subscribers = self
            .subscribers
            .lock()
            .map_err(|_| EventRouterError::LockPoisoned)?;
        let mut delivered = 0;

        subscribers.retain(|subscriber| match subscriber.send(event.clone()) {
            Ok(()) => {
                delivered += 1;
                true
            }
            Err(_) => false,
        });

        Ok(delivered)
    }

    pub fn subscriber_count(&self) -> Result<usize, EventRouterError> {
        self.subscribers
            .lock()
            .map(|subscribers| subscribers.len())
            .map_err(|_| EventRouterError::LockPoisoned)
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum EventRouterError {
    #[error("event router subscriber lock was poisoned")]
    LockPoisoned,
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum EventValidationError {
    #[error("event type must contain between 1 and 200 bytes")]
    InvalidEventType,
    #[error("event source must contain between 1 and 200 bytes")]
    InvalidSource,
    #[error("event schema version must be greater than zero")]
    InvalidSchemaVersion,
    #[error("event timestamp must not be negative")]
    InvalidTimestamp,
}

#[cfg(test)]
mod tests {
    use super::{EventEnvelope, EventRouter, EventValidationError};
    use roktan_core::Id;
    use serde_json::json;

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
    fn constructs_normalized_event() {
        let event = EventEnvelope::new(
            Id::new(),
            Id::new(),
            " stream.started ",
            1,
            42,
            " obs ",
            json!({}),
        )
        .unwrap();

        assert_eq!(event.event_type(), "stream.started");
        assert_eq!(event.source(), "obs");
    }

    #[test]
    fn rejects_invalid_event_metadata() {
        let original = event();
        assert_eq!(
            EventEnvelope::new(
                original.id(),
                original.workspace_id(),
                " ",
                1,
                42,
                "obs",
                json!({}),
            )
            .unwrap_err(),
            EventValidationError::InvalidEventType
        );
    }

    #[test]
    fn fans_out_events_to_all_subscribers() {
        let router = EventRouter::new();
        let first = router.subscribe().unwrap();
        let second = router.subscribe().unwrap();
        let event = event();

        assert_eq!(router.publish(&event).unwrap(), 2);
        assert_eq!(first.recv().unwrap(), event);
        assert_eq!(second.recv().unwrap(), event);
    }

    #[test]
    fn removes_disconnected_subscribers() {
        let router = EventRouter::new();
        let receiver = router.subscribe().unwrap();
        drop(receiver);

        assert_eq!(router.publish(&event()).unwrap(), 0);
        assert_eq!(router.subscriber_count().unwrap(), 0);
    }
}
