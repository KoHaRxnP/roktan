//! Stable contracts for adapters to external applications and services.

use roktan_core::Id;
use roktan_events::EventEnvelope;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct IntegrationDescriptor {
    id: String,
    display_name: String,
    api_version: u16,
}

impl IntegrationDescriptor {
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        api_version: u16,
    ) -> Result<Self, IntegrationContractError> {
        let id = id.into().trim().to_ascii_lowercase();
        let display_name = display_name.into().trim().to_owned();
        if !valid_id(&id) {
            return Err(IntegrationContractError::InvalidIntegrationId);
        }
        if display_name.is_empty() || display_name.len() > 120 {
            return Err(IntegrationContractError::InvalidDisplayName);
        }
        if api_version == 0 {
            return Err(IntegrationContractError::InvalidApiVersion);
        }
        Ok(Self {
            id,
            display_name,
            api_version,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    pub fn api_version(&self) -> u16 {
        self.api_version
    }
}

fn valid_id(value: &str) -> bool {
    let Some((namespace, name)) = value.split_once('.') else {
        return false;
    };
    !namespace.is_empty()
        && !name.is_empty()
        && value.len() <= 160
        && namespace
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Capability(String);

impl Capability {
    pub fn new(value: impl Into<String>) -> Result<Self, IntegrationContractError> {
        let value = value.into().trim().to_ascii_lowercase();
        if value.is_empty()
            || value.len() > 120
            || !value.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_'
            })
            || value.starts_with('.')
            || value.ends_with('.')
            || value.contains("..")
        {
            return Err(IntegrationContractError::InvalidCapability);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationState {
    Stopped,
    Starting,
    Ready,
    Degraded,
    Stopping,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntegrationContext {
    workspace_id: Id,
}

impl IntegrationContext {
    pub fn new(workspace_id: Id) -> Self {
        Self { workspace_id }
    }
    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntegrationCommand {
    request_id: Id,
    capability: Capability,
    input: Value,
}

impl IntegrationCommand {
    pub fn new(request_id: Id, capability: Capability, input: Value) -> Self {
        Self {
            request_id,
            capability,
            input,
        }
    }
    pub fn request_id(&self) -> Id {
        self.request_id
    }
    pub fn capability(&self) -> &Capability {
        &self.capability
    }
    pub fn input(&self) -> &Value {
        &self.input
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntegrationResponse {
    request_id: Id,
    output: Value,
}

impl IntegrationResponse {
    pub fn new(request_id: Id, output: Value) -> Self {
        Self { request_id, output }
    }
    pub fn request_id(&self) -> Id {
        self.request_id
    }
    pub fn output(&self) -> &Value {
        &self.output
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationActionRetrySafety {
    Idempotent,
    AtMostOnce,
    ManualOnly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntegrationActionDescriptor {
    id: String,
    display_name: String,
    version: u16,
    capability: Capability,
    input_schema: Value,
    retry_safety: IntegrationActionRetrySafety,
}

impl IntegrationActionDescriptor {
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        version: u16,
        capability: Capability,
        input_schema: Value,
        retry_safety: IntegrationActionRetrySafety,
    ) -> Result<Self, IntegrationContractError> {
        let id = id.into().trim().to_ascii_lowercase();
        let display_name = display_name.into().trim().to_owned();
        if !valid_id(&id) {
            return Err(IntegrationContractError::InvalidActionId);
        }
        if display_name.is_empty() || display_name.len() > 120 {
            return Err(IntegrationContractError::InvalidActionDisplayName);
        }
        if version == 0 {
            return Err(IntegrationContractError::InvalidActionVersion);
        }
        if !input_schema.is_object() || jsonschema::validator_for(&input_schema).is_err() {
            return Err(IntegrationContractError::InvalidInputSchema);
        }
        Ok(Self {
            id,
            display_name,
            version,
            capability,
            input_schema,
            retry_safety,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    pub fn version(&self) -> u16 {
        self.version
    }
    pub fn capability(&self) -> &Capability {
        &self.capability
    }
    pub fn input_schema(&self) -> &Value {
        &self.input_schema
    }
    pub fn retry_safety(&self) -> IntegrationActionRetrySafety {
        self.retry_safety
    }
}

/// Adapters must not bypass host authorization and should bound all I/O with timeouts.
pub trait IntegrationAdapter: Send + Sync {
    fn descriptor(&self) -> &IntegrationDescriptor;
    fn capabilities(&self) -> &[Capability];
    fn state(&self) -> IntegrationState;
    fn start(&mut self, context: IntegrationContext) -> Result<(), IntegrationError>;
    fn stop(&mut self) -> Result<(), IntegrationError>;
    fn execute(
        &mut self,
        command: IntegrationCommand,
    ) -> Result<IntegrationResponse, IntegrationError>;

    fn actions(&self) -> Vec<IntegrationActionDescriptor> {
        Vec::new()
    }

    /// Inspects whether the desired state described by a read-capability command
    /// is already satisfied. None means unsupported; Some(false) means not satisfied.
    fn reconcile(&mut self, command: IntegrationCommand) -> Result<Option<bool>, IntegrationError> {
        let _ = command;
        Ok(None)
    }

    /// Returns a stable view of unacknowledged events without removing them.
    fn pending_events(&mut self, limit: usize) -> Vec<EventEnvelope> {
        let _ = limit;
        Vec::new()
    }

    /// Acknowledges events only after the host has durably accepted them.
    /// Implementations must reject unknown IDs and leave the pending set unchanged on error.
    fn acknowledge_events(&mut self, event_ids: &[Id]) -> Result<(), IntegrationError> {
        let mut unique = HashSet::new();
        if event_ids.iter().any(|id| !unique.insert(*id)) {
            return Err(IntegrationError::new(
                "events.duplicate_ack_id",
                "Acknowledgement contains duplicate event IDs",
                false,
            )
            .expect("static integration error is valid"));
        }
        if event_ids.is_empty() {
            return Ok(());
        }
        Err(IntegrationError::new(
            "events.acknowledgement_unsupported",
            "This integration does not support event acknowledgements",
            false,
        )
        .expect("static integration error is valid"))
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum IntegrationContractError {
    #[error("integration id must use a valid namespace.name format")]
    InvalidIntegrationId,
    #[error("display name must contain between 1 and 120 bytes")]
    InvalidDisplayName,
    #[error("integration API version must be greater than zero")]
    InvalidApiVersion,
    #[error("capability must be a valid non-empty identifier")]
    InvalidCapability,
    #[error("action id must use a valid namespace.name format")]
    InvalidActionId,
    #[error("action display name must contain between 1 and 120 bytes")]
    InvalidActionDisplayName,
    #[error("action version must be greater than zero")]
    InvalidActionVersion,
    #[error("action input schema must be a JSON object")]
    InvalidInputSchema,
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{message}")]
pub struct IntegrationError {
    code: String,
    message: String,
    retryable: bool,
}

impl IntegrationError {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        retryable: bool,
    ) -> Result<Self, IntegrationContractError> {
        let code = code.into().trim().to_ascii_lowercase();
        let message = message.into().trim().to_owned();
        if code.is_empty()
            || code.len() > 80
            || !code.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_' || b == b'-'
            })
        {
            return Err(IntegrationContractError::InvalidCapability);
        }
        if message.is_empty() || message.len() > 500 {
            return Err(IntegrationContractError::InvalidDisplayName);
        }
        Ok(Self {
            code,
            message,
            retryable,
        })
    }

    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn is_retryable(&self) -> bool {
        self.retryable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_descriptor_and_capability() {
        let descriptor = IntegrationDescriptor::new(" OBS.Core ", " OBS Studio ", 1).unwrap();
        let capability = Capability::new(" Scene.List.Read ").unwrap();
        assert_eq!(descriptor.id(), "obs.core");
        assert_eq!(descriptor.display_name(), "OBS Studio");
        assert_eq!(capability.as_str(), "scene.list.read");
    }

    #[test]
    fn rejects_invalid_contract_values() {
        assert_eq!(
            IntegrationDescriptor::new("obs", "OBS", 1).unwrap_err(),
            IntegrationContractError::InvalidIntegrationId
        );
        assert_eq!(
            IntegrationDescriptor::new("obs.core", "OBS", 0).unwrap_err(),
            IntegrationContractError::InvalidApiVersion
        );
        assert_eq!(
            Capability::new("scene..switch").unwrap_err(),
            IntegrationContractError::InvalidCapability
        );
    }

    #[test]
    fn command_and_response_preserve_request_identity() {
        let request_id = Id::new();
        let command = IntegrationCommand::new(
            request_id,
            Capability::new("scene.list.read").unwrap(),
            json!({}),
        );
        let response = IntegrationResponse::new(request_id, json!({"scenes": []}));
        assert_eq!(command.request_id(), response.request_id());
        assert_eq!(command.capability().as_str(), "scene.list.read");
        assert_eq!(response.output(), &json!({"scenes": []}));
    }

    #[test]
    fn action_descriptor_validates_contract_and_normalizes_identity() {
        let descriptor = IntegrationActionDescriptor::new(
            " OBS.Scene_Switch ",
            " Switch scene ",
            1,
            Capability::new("scene.switch").unwrap(),
            json!({"type": "object"}),
            IntegrationActionRetrySafety::Idempotent,
        )
        .unwrap();

        assert_eq!(descriptor.id(), "obs.scene_switch");
        assert_eq!(descriptor.display_name(), "Switch scene");
        assert_eq!(descriptor.version(), 1);
        assert_eq!(descriptor.capability().as_str(), "scene.switch");
        assert_eq!(
            descriptor.retry_safety(),
            IntegrationActionRetrySafety::Idempotent
        );
    }

    #[test]
    fn action_descriptor_rejects_invalid_fields_with_specific_errors() {
        let capability = Capability::new("scene.switch").unwrap();
        let schema = json!({"type": "object"});
        let safety = IntegrationActionRetrySafety::Idempotent;

        assert_eq!(
            IntegrationActionDescriptor::new(
                "invalid",
                "Action",
                1,
                capability.clone(),
                schema.clone(),
                safety
            )
            .unwrap_err(),
            IntegrationContractError::InvalidActionId
        );
        assert_eq!(
            IntegrationActionDescriptor::new(
                "obs.scene_switch",
                "",
                1,
                capability.clone(),
                schema.clone(),
                safety
            )
            .unwrap_err(),
            IntegrationContractError::InvalidActionDisplayName
        );
        assert_eq!(
            IntegrationActionDescriptor::new(
                "obs.scene_switch",
                "Action",
                0,
                capability.clone(),
                schema.clone(),
                safety
            )
            .unwrap_err(),
            IntegrationContractError::InvalidActionVersion
        );
        assert_eq!(
            IntegrationActionDescriptor::new(
                "obs.scene_switch",
                "Action",
                1,
                capability,
                json!([]),
                safety
            )
            .unwrap_err(),
            IntegrationContractError::InvalidInputSchema
        );
        assert_eq!(
            IntegrationActionDescriptor::new(
                "obs.scene_switch",
                "Action",
                1,
                Capability::new("scene.switch").unwrap(),
                json!({"type": "not-a-json-schema-type"}),
                safety
            )
            .unwrap_err(),
            IntegrationContractError::InvalidInputSchema
        );
    }

    #[test]
    fn action_descriptor_round_trips_through_serde() {
        let descriptor = IntegrationActionDescriptor::new(
            "obs.scene_switch",
            "Switch scene",
            1,
            Capability::new("scene.switch").unwrap(),
            json!({"type": "object", "required": ["scene_name"]}),
            IntegrationActionRetrySafety::Idempotent,
        )
        .unwrap();

        let encoded = serde_json::to_string(&descriptor).unwrap();
        let decoded: IntegrationActionDescriptor = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, descriptor);
    }

    #[test]
    fn integration_error_exposes_retryability() {
        let error =
            IntegrationError::new("connection.timeout", "Connection timed out", true).unwrap();
        assert_eq!(error.code(), "connection.timeout");
        assert!(error.is_retryable());
    }
}
