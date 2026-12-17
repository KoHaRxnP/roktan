//! In-process lifecycle and command supervision for integration adapters.

use roktan_application::{IntegrationEventSource, IntegrationEventSourceError};
use roktan_core::Id;
use roktan_events::EventEnvelope;
use roktan_integration::{
    Capability, IntegrationActionDescriptor, IntegrationAdapter, IntegrationCommand,
    IntegrationContext, IntegrationDescriptor, IntegrationError, IntegrationResponse,
    IntegrationState,
};
use std::{
    collections::{BTreeMap, HashSet},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Mutex},
};
use thiserror::Error;

type SharedAdapter = Arc<Mutex<Box<dyn IntegrationAdapter>>>;

struct Entry {
    descriptor: IntegrationDescriptor,
    capabilities: Vec<Capability>,
    adapter: SharedAdapter,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntegrationSnapshot {
    pub descriptor: IntegrationDescriptor,
    pub capabilities: Vec<Capability>,
    pub state: IntegrationState,
}

#[derive(Default)]
pub struct IntegrationRuntime {
    entries: Mutex<BTreeMap<String, Entry>>,
}

impl IntegrationRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &self,
        adapter: Box<dyn IntegrationAdapter>,
    ) -> Result<IntegrationDescriptor, RuntimeError> {
        let descriptor = adapter.descriptor().clone();
        let capabilities = adapter.capabilities().to_vec();
        let mut unique = HashSet::new();
        if capabilities.iter().any(|item| !unique.insert(item.clone())) {
            return Err(RuntimeError::DuplicateCapability(
                descriptor.id().to_owned(),
            ));
        }

        let mut entries = self
            .entries
            .lock()
            .map_err(|_| RuntimeError::LockPoisoned)?;
        if entries.contains_key(descriptor.id()) {
            return Err(RuntimeError::AlreadyRegistered(descriptor.id().to_owned()));
        }
        entries.insert(
            descriptor.id().to_owned(),
            Entry {
                descriptor: descriptor.clone(),
                capabilities,
                adapter: Arc::new(Mutex::new(adapter)),
            },
        );
        Ok(descriptor)
    }

    pub fn start(&self, id: &str, workspace_id: Id) -> Result<(), RuntimeError> {
        let adapter = self.adapter(id)?;
        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        self.call_adapter(
            id,
            catch_unwind(AssertUnwindSafe(|| {
                adapter.start(IntegrationContext::new(workspace_id))
            })),
        )
    }

    pub fn stop(&self, id: &str) -> Result<(), RuntimeError> {
        let adapter = self.adapter(id)?;
        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        self.call_adapter(id, catch_unwind(AssertUnwindSafe(|| adapter.stop())))
    }

    pub fn execute(
        &self,
        id: &str,
        command: IntegrationCommand,
    ) -> Result<IntegrationResponse, RuntimeError> {
        let (capabilities, adapter) = self.entry(id)?;
        if !capabilities.contains(command.capability()) {
            return Err(RuntimeError::CapabilityNotGranted {
                integration_id: id.into(),
                capability: command.capability().as_str().into(),
            });
        }

        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        let state = catch_unwind(AssertUnwindSafe(|| adapter.state()))
            .map_err(|_| RuntimeError::AdapterPanicked(id.into()))?;
        if state != IntegrationState::Ready {
            return Err(RuntimeError::NotReady {
                integration_id: id.into(),
                state,
            });
        }

        let request_id = command.request_id();
        let response = match catch_unwind(AssertUnwindSafe(|| adapter.execute(command))) {
            Ok(result) => result.map_err(|source| RuntimeError::Adapter {
                integration_id: id.into(),
                source,
            })?,
            Err(_) => return Err(RuntimeError::AdapterPanicked(id.into())),
        };
        if response.request_id() != request_id {
            return Err(RuntimeError::MismatchedRequestId(id.into()));
        }
        Ok(response)
    }

    /// Discovers versioned automation actions advertised by a registered adapter.
    pub fn actions(&self, id: &str) -> Result<Vec<IntegrationActionDescriptor>, RuntimeError> {
        let adapter = self.adapter(id)?;
        let adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        let actions = catch_unwind(AssertUnwindSafe(|| adapter.actions()))
            .map_err(|_| RuntimeError::AdapterPanicked(id.into()))?;
        let mut unique = HashSet::new();
        for action in &actions {
            if !unique.insert(action.id().to_owned()) {
                return Err(RuntimeError::DuplicateAction(id.into(), action.id().into()));
            }
            if !adapter.capabilities().contains(action.capability()) {
                return Err(RuntimeError::ActionCapabilityNotGranted {
                    integration_id: id.into(),
                    action_id: action.id().into(),
                    capability: action.capability().as_str().into(),
                });
            }
        }
        Ok(actions)
    }

    /// Executes a discovered, versioned action through the adapter's existing
    /// capability command path. The descriptor remains the source of authority
    /// for the capability required by the action.
    pub fn execute_action(
        &self,
        integration_id: &str,
        action_id: &str,
        version: u16,
        request_id: Id,
        input: serde_json::Value,
    ) -> Result<IntegrationResponse, RuntimeError> {
        let actions = self.actions(integration_id)?;
        let action = actions
            .into_iter()
            .find(|action| action.id() == action_id)
            .ok_or_else(|| RuntimeError::ActionNotFound {
                integration_id: integration_id.into(),
                action_id: action_id.into(),
            })?;

        if action.version() != version {
            return Err(RuntimeError::ActionVersionMismatch {
                integration_id: integration_id.into(),
                action_id: action_id.into(),
                requested: version,
                available: action.version(),
            });
        }

        let validator = jsonschema::validator_for(action.input_schema()).map_err(|error| {
            RuntimeError::InvalidActionSchema {
                integration_id: integration_id.into(),
                action_id: action_id.into(),
                message: error.to_string(),
            }
        })?;
        if let Err(error) = validator.validate(&input) {
            return Err(RuntimeError::InvalidActionInput {
                integration_id: integration_id.into(),
                action_id: action_id.into(),
                message: error.to_string(),
            });
        }

        self.execute(
            integration_id,
            IntegrationCommand::new(request_id, action.capability().clone(), input),
        )
    }

    /// Asks an adapter to inspect a desired state without executing a mutation.
    /// Returns None when the adapter does not implement reconciliation for this command.
    pub fn reconcile(
        &self,
        id: &str,
        command: IntegrationCommand,
    ) -> Result<Option<bool>, RuntimeError> {
        let (capabilities, adapter) = self.entry(id)?;
        if !capabilities.contains(command.capability()) {
            return Err(RuntimeError::CapabilityNotGranted {
                integration_id: id.into(),
                capability: command.capability().as_str().into(),
            });
        }
        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        let state = catch_unwind(AssertUnwindSafe(|| adapter.state()))
            .map_err(|_| RuntimeError::AdapterPanicked(id.into()))?;
        if state != IntegrationState::Ready {
            return Err(RuntimeError::NotReady {
                integration_id: id.into(),
                state,
            });
        }
        match catch_unwind(AssertUnwindSafe(|| adapter.reconcile(command))) {
            Ok(result) => result.map_err(|source| RuntimeError::Adapter {
                integration_id: id.into(),
                source,
            }),
            Err(_) => Err(RuntimeError::AdapterPanicked(id.into())),
        }
    }

    /// Returns pending integration events without acknowledging or removing them.
    pub fn pending_events(
        &self,
        id: &str,
        limit: usize,
    ) -> Result<Vec<EventEnvelope>, RuntimeError> {
        if limit == 0 || limit > 1_000 {
            return Err(RuntimeError::InvalidEventLimit);
        }
        let adapter = self.adapter(id)?;
        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        catch_unwind(AssertUnwindSafe(|| adapter.pending_events(limit)))
            .map_err(|_| RuntimeError::AdapterPanicked(id.into()))
    }

    /// Acknowledges only events previously exposed by the adapter's pending view.
    pub fn acknowledge_events(&self, id: &str, event_ids: &[Id]) -> Result<(), RuntimeError> {
        let adapter = self.adapter(id)?;
        let mut adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        match catch_unwind(AssertUnwindSafe(|| adapter.acknowledge_events(event_ids))) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(source)) => Err(RuntimeError::Adapter {
                integration_id: id.into(),
                source,
            }),
            Err(_) => Err(RuntimeError::AdapterPanicked(id.into())),
        }
    }

    pub fn snapshot(&self, id: &str) -> Result<IntegrationSnapshot, RuntimeError> {
        let (descriptor, capabilities, adapter) = self.snapshot_entry(id)?;
        let adapter = adapter
            .lock()
            .map_err(|_| RuntimeError::AdapterLockPoisoned(id.into()))?;
        let state = catch_unwind(AssertUnwindSafe(|| adapter.state()))
            .map_err(|_| RuntimeError::AdapterPanicked(id.into()))?;
        Ok(IntegrationSnapshot {
            descriptor,
            capabilities,
            state,
        })
    }

    fn call_adapter(
        &self,
        id: &str,
        result: Result<Result<(), IntegrationError>, Box<dyn std::any::Any + Send>>,
    ) -> Result<(), RuntimeError> {
        match result {
            Ok(Ok(())) => Ok(()),
            Ok(Err(source)) => Err(RuntimeError::Adapter {
                integration_id: id.into(),
                source,
            }),
            Err(_) => Err(RuntimeError::AdapterPanicked(id.into())),
        }
    }

    fn adapter(&self, id: &str) -> Result<SharedAdapter, RuntimeError> {
        self.entry(id).map(|(_, adapter)| adapter)
    }

    fn entry(&self, id: &str) -> Result<(Vec<Capability>, SharedAdapter), RuntimeError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| RuntimeError::LockPoisoned)?;
        let entry = entries
            .get(id)
            .ok_or_else(|| RuntimeError::NotFound(id.into()))?;
        Ok((entry.capabilities.clone(), Arc::clone(&entry.adapter)))
    }

    fn snapshot_entry(
        &self,
        id: &str,
    ) -> Result<(IntegrationDescriptor, Vec<Capability>, SharedAdapter), RuntimeError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| RuntimeError::LockPoisoned)?;
        let entry = entries
            .get(id)
            .ok_or_else(|| RuntimeError::NotFound(id.into()))?;
        Ok((
            entry.descriptor.clone(),
            entry.capabilities.clone(),
            Arc::clone(&entry.adapter),
        ))
    }
}

impl IntegrationEventSource for IntegrationRuntime {
    fn pending_events(
        &self,
        integration_id: &str,
        limit: usize,
    ) -> Result<Vec<EventEnvelope>, IntegrationEventSourceError> {
        IntegrationRuntime::pending_events(self, integration_id, limit)
            .map_err(|error| IntegrationEventSourceError::new(error.to_string()))
    }

    fn acknowledge_events(
        &self,
        integration_id: &str,
        event_ids: &[Id],
    ) -> Result<(), IntegrationEventSourceError> {
        IntegrationRuntime::acknowledge_events(self, integration_id, event_ids)
            .map_err(|error| IntegrationEventSourceError::new(error.to_string()))
    }
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("integration registry lock was poisoned")]
    LockPoisoned,
    #[error("integration adapter lock was poisoned: {0}")]
    AdapterLockPoisoned(String),
    #[error("integration is not registered: {0}")]
    NotFound(String),
    #[error("integration is already registered: {0}")]
    AlreadyRegistered(String),
    #[error("integration advertises duplicate capabilities: {0}")]
    DuplicateCapability(String),
    #[error("capability {capability} is not advertised by {integration_id}")]
    CapabilityNotGranted {
        integration_id: String,
        capability: String,
    },
    #[error("integration {integration_id} is not ready: {state:?}")]
    NotReady {
        integration_id: String,
        state: IntegrationState,
    },
    #[error("integration {0} advertises duplicate action {1}")]
    DuplicateAction(String, String),
    #[error("action {action_id} is not advertised by integration {integration_id}")]
    ActionNotFound {
        integration_id: String,
        action_id: String,
    },
    #[error(
        "action {action_id} on {integration_id} requested version {requested}, available version is {available}"
    )]
    ActionVersionMismatch {
        integration_id: String,
        action_id: String,
        requested: u16,
        available: u16,
    },
    #[error(
        "action {action_id} on {integration_id} requires unadvertised capability {capability}"
    )]
    ActionCapabilityNotGranted {
        integration_id: String,
        action_id: String,
        capability: String,
    },
    #[error("action {action_id} on {integration_id} has an invalid JSON Schema: {message}")]
    InvalidActionSchema {
        integration_id: String,
        action_id: String,
        message: String,
    },
    #[error("input for action {action_id} on {integration_id} is invalid: {message}")]
    InvalidActionInput {
        integration_id: String,
        action_id: String,
        message: String,
    },
    #[error("integration event limit must be between 1 and 1000")]
    InvalidEventLimit,
    #[error("integration adapter panicked: {0}")]
    AdapterPanicked(String),
    #[error("integration returned a mismatched request id: {0}")]
    MismatchedRequestId(String),
    #[error("integration adapter failed ({integration_id}): {source}")]
    Adapter {
        integration_id: String,
        #[source]
        source: IntegrationError,
    },
}

impl RuntimeError {
    /// Returns the integration-provided failure contract when an adapter supplied the error.
    pub fn integration_error(&self) -> Option<&IntegrationError> {
        match self {
            Self::Adapter { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeAdapter {
        descriptor: IntegrationDescriptor,
        capabilities: Vec<Capability>,
        state: IntegrationState,
    }

    impl FakeAdapter {
        fn new() -> Self {
            Self {
                descriptor: IntegrationDescriptor::new("test.fake", "Fake", 1).unwrap(),
                capabilities: vec![Capability::new("scene.list.read").unwrap()],
                state: IntegrationState::Stopped,
            }
        }
    }

    impl IntegrationAdapter for FakeAdapter {
        fn descriptor(&self) -> &IntegrationDescriptor {
            &self.descriptor
        }

        fn capabilities(&self) -> &[Capability] {
            &self.capabilities
        }

        fn state(&self) -> IntegrationState {
            self.state
        }

        fn actions(&self) -> Vec<IntegrationActionDescriptor> {
            vec![IntegrationActionDescriptor::new(
                "test.echo",
                "Echo",
                1,
                Capability::new("scene.list.read").unwrap(),
                json!({
                    "type": "object",
                    "properties": {"message": {"type": "string"}},
                    "required": ["message"],
                    "additionalProperties": false
                }),
                roktan_integration::IntegrationActionRetrySafety::Idempotent,
            )
            .unwrap()]
        }

        fn start(&mut self, _: IntegrationContext) -> Result<(), IntegrationError> {
            self.state = IntegrationState::Ready;
            Ok(())
        }

        fn stop(&mut self) -> Result<(), IntegrationError> {
            self.state = IntegrationState::Stopped;
            Ok(())
        }

        fn execute(
            &mut self,
            command: IntegrationCommand,
        ) -> Result<IntegrationResponse, IntegrationError> {
            Ok(IntegrationResponse::new(
                command.request_id(),
                json!({"ok": true}),
            ))
        }
    }

    #[test]
    fn lifecycle_and_command_execution_work() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        assert_eq!(
            runtime.snapshot("test.fake").unwrap().state,
            IntegrationState::Stopped
        );
        runtime.start("test.fake", Id::new()).unwrap();
        let command = IntegrationCommand::new(
            Id::new(),
            Capability::new("scene.list.read").unwrap(),
            json!({}),
        );
        assert_eq!(
            runtime.execute("test.fake", command).unwrap().output(),
            &json!({"ok": true})
        );
        runtime.stop("test.fake").unwrap();
        assert_eq!(
            runtime.snapshot("test.fake").unwrap().state,
            IntegrationState::Stopped
        );
    }

    #[test]
    fn capability_and_lifecycle_are_enforced() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        let command = IntegrationCommand::new(
            Id::new(),
            Capability::new("scene.list.read").unwrap(),
            json!({}),
        );
        assert!(matches!(
            runtime.execute("test.fake", command),
            Err(RuntimeError::NotReady { .. })
        ));
        runtime.start("test.fake", Id::new()).unwrap();
        let command = IntegrationCommand::new(
            Id::new(),
            Capability::new("scene.switch").unwrap(),
            json!({}),
        );
        assert!(matches!(
            runtime.execute("test.fake", command),
            Err(RuntimeError::CapabilityNotGranted { .. })
        ));
    }

    #[test]
    fn discovered_action_dispatches_using_its_declared_capability() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        runtime.start("test.fake", Id::new()).unwrap();

        let response = runtime
            .execute_action(
                "test.fake",
                "test.echo",
                1,
                Id::new(),
                json!({"message": "hello"}),
            )
            .unwrap();

        assert_eq!(response.output(), &json!({"ok": true}));
    }

    #[test]
    fn action_dispatch_rejects_unknown_and_mismatched_versions() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();

        assert!(matches!(
            runtime.execute_action("test.fake", "test.missing", 1, Id::new(), json!({})),
            Err(RuntimeError::ActionNotFound { .. })
        ));
        assert!(matches!(
            runtime.execute_action("test.fake", "test.echo", 2, Id::new(), json!({})),
            Err(RuntimeError::ActionVersionMismatch {
                requested: 2,
                available: 1,
                ..
            })
        ));
    }

    #[test]
    fn action_dispatch_rejects_missing_required_input() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        runtime.start("test.fake", Id::new()).unwrap();

        assert!(matches!(
            runtime.execute_action("test.fake", "test.echo", 1, Id::new(), json!({})),
            Err(RuntimeError::InvalidActionInput { .. })
        ));
    }

    #[test]
    fn action_dispatch_rejects_wrong_input_type() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        runtime.start("test.fake", Id::new()).unwrap();

        assert!(matches!(
            runtime.execute_action(
                "test.fake",
                "test.echo",
                1,
                Id::new(),
                json!({"message": 42})
            ),
            Err(RuntimeError::InvalidActionInput { .. })
        ));
    }

    #[test]
    fn action_dispatch_rejects_additional_input_properties() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        runtime.start("test.fake", Id::new()).unwrap();

        assert!(matches!(
            runtime.execute_action(
                "test.fake",
                "test.echo",
                1,
                Id::new(),
                json!({"message": "hello", "unexpected": true})
            ),
            Err(RuntimeError::InvalidActionInput { .. })
        ));
    }

    #[test]
    fn duplicate_registration_is_rejected() {
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(FakeAdapter::new())).unwrap();
        assert!(matches!(
            runtime.register(Box::new(FakeAdapter::new())),
            Err(RuntimeError::AlreadyRegistered(_))
        ));
    }
}
