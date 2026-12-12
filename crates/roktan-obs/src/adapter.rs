use crate::{
    build_identify, build_request, normalize_event, parse_hello, parse_identified, parse_message,
    parse_request_response, parse_scene_list, ObsError, ObsMessage,
};
use roktan_core::Id;
use roktan_events::EventEnvelope;
use roktan_integration::{
    Capability, IntegrationAdapter, IntegrationCommand, IntegrationContext, IntegrationDescriptor,
    IntegrationError, IntegrationResponse, IntegrationState,
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    net::TcpStream,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tungstenite::{connect, stream::MaybeTlsStream, Message, WebSocket};

type ObsSocket = WebSocket<MaybeTlsStream<TcpStream>>;

const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ObsAdapterConfig {
    endpoint: String,
    password: Option<String>,
    event_subscriptions: u32,
}

impl ObsAdapterConfig {
    pub fn new(
        endpoint: impl Into<String>,
        password: Option<String>,
        event_subscriptions: u32,
    ) -> Result<Self, IntegrationError> {
        let endpoint = endpoint.into().trim().to_owned();
        if !(endpoint.starts_with("ws://") || endpoint.starts_with("wss://"))
            || endpoint.len() > 2048
        {
            return Err(adapter_error(
                "obs.invalid_endpoint",
                "OBS endpoint must be a valid ws:// or wss:// URL",
                false,
            ));
        }
        Ok(Self {
            endpoint,
            password,
            event_subscriptions,
        })
    }
}

pub struct ObsAdapter {
    descriptor: IntegrationDescriptor,
    capabilities: Vec<Capability>,
    config: ObsAdapterConfig,
    state: IntegrationState,
    workspace_id: Option<Id>,
    socket: Option<ObsSocket>,
    events: VecDeque<EventEnvelope>,
}

impl ObsAdapter {
    pub fn new(config: ObsAdapterConfig) -> Result<Self, IntegrationError> {
        let descriptor = IntegrationDescriptor::new("obs.core", "OBS Studio", 1)
            .map_err(|error| adapter_error("obs.invalid_contract", &error.to_string(), false))?;
        let capabilities = ["scene.list.read", "scene.switch"]
            .into_iter()
            .map(|value| {
                Capability::new(value).map_err(|error| {
                    adapter_error("obs.invalid_contract", &error.to_string(), false)
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            descriptor,
            capabilities,
            config,
            state: IntegrationState::Stopped,
            workspace_id: None,
            socket: None,
            events: VecDeque::new(),
        })
    }

    /// Returns normalized OBS events received while servicing commands.
    ///
    /// The current synchronous adapter reads events while waiting for request
    /// responses. A dedicated event pump will replace this polling model.
    pub fn drain_events(&mut self) -> Vec<EventEnvelope> {
        self.events.drain(..).collect()
    }

    fn connect_and_identify(&mut self) -> Result<ObsSocket, IntegrationError> {
        let (mut socket, _) = connect(self.config.endpoint.as_str())
            .map_err(|error| adapter_error("obs.connect_failed", &error.to_string(), true))?;
        set_socket_timeouts(&mut socket)?;

        let hello_message = read_protocol_message(&mut socket)?;
        let hello = parse_hello(&hello_message)
            .map_err(|error| protocol_error("obs.invalid_hello", error))?;
        let identify = build_identify(
            &hello,
            self.config.password.as_deref(),
            self.config.event_subscriptions,
        )
        .map_err(|error| protocol_error("obs.identify_failed", error))?;
        write_protocol_message(&mut socket, &identify)?;

        loop {
            let message = read_protocol_message(&mut socket)?;
            if message.op == 2 {
                let negotiated = parse_identified(&message)
                    .map_err(|error| protocol_error("obs.invalid_identified", error))?;
                if negotiated != crate::OBS_RPC_VERSION {
                    return Err(adapter_error(
                        "obs.unsupported_negotiated_rpc",
                        "OBS negotiated an unsupported RPC version",
                        false,
                    ));
                }
                return Ok(socket);
            }
        }
    }

    fn execute_request(
        &mut self,
        request_type: &str,
        request_data: Value,
        request_id: Id,
    ) -> Result<Value, IntegrationError> {
        let request_id_text = request_id.to_string();
        let request = build_request(request_type, &request_id_text, request_data)
            .map_err(|error| protocol_error("obs.invalid_request", error))?;
        let workspace_id = self.workspace_id.ok_or_else(|| {
            adapter_error(
                "obs.workspace_missing",
                "OBS workspace context is missing",
                false,
            )
        })?;
        let mut received_events = Vec::new();

        let output = {
            let socket = self
                .socket
                .as_mut()
                .ok_or_else(|| adapter_error("obs.not_connected", "OBS is not connected", true))?;
            write_protocol_message(socket, &request)?;

            loop {
                let message = read_protocol_message(socket)?;
                match message.op {
                    5 => {
                        if let Some(event) = normalize_event_now(&message, workspace_id)? {
                            received_events.push(event);
                        }
                    }
                    7 => {
                        let response = parse_request_response(&message)
                            .map_err(|error| protocol_error("obs.invalid_response", error))?;
                        if response.request_id != request_id_text {
                            return Err(adapter_error(
                                "obs.mismatched_request_id",
                                "OBS returned a response for a different request",
                                false,
                            ));
                        }
                        if response.request_type != request_type {
                            return Err(adapter_error(
                                "obs.mismatched_request_type",
                                "OBS returned a response for a different request type",
                                false,
                            ));
                        }
                        if !response.success {
                            return Err(adapter_error(
                                "obs.request_failed",
                                &format!(
                                    "OBS request failed ({}): {}",
                                    response.code,
                                    response.comment.unwrap_or_default()
                                ),
                                false,
                            ));
                        }
                        break response.response_data;
                    }
                    _ => {
                        return Err(adapter_error(
                            "obs.unexpected_message",
                            "OBS sent an unexpected message while waiting for a request response",
                            false,
                        ));
                    }
                }
            }
        };

        self.events.extend(received_events);
        Ok(output)
    }
}

impl IntegrationAdapter for ObsAdapter {
    fn descriptor(&self) -> &IntegrationDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    fn state(&self) -> IntegrationState {
        self.state
    }

    fn start(&mut self, context: IntegrationContext) -> Result<(), IntegrationError> {
        if self.state != IntegrationState::Stopped {
            return Err(adapter_error(
                "obs.invalid_state",
                "OBS adapter can only be started from the stopped state",
                false,
            ));
        }
        self.state = IntegrationState::Starting;
        self.workspace_id = Some(context.workspace_id());
        match self.connect_and_identify() {
            Ok(socket) => {
                self.socket = Some(socket);
                self.state = IntegrationState::Ready;
                Ok(())
            }
            Err(error) => {
                self.state = IntegrationState::Failed;
                self.workspace_id = None;
                Err(error)
            }
        }
    }

    fn stop(&mut self) -> Result<(), IntegrationError> {
        self.state = IntegrationState::Stopping;
        if let Some(mut socket) = self.socket.take() {
            let _ = socket.close(None);
        }
        self.workspace_id = None;
        self.events.clear();
        self.state = IntegrationState::Stopped;
        Ok(())
    }

    fn execute(
        &mut self,
        command: IntegrationCommand,
    ) -> Result<IntegrationResponse, IntegrationError> {
        if self.state != IntegrationState::Ready {
            return Err(adapter_error(
                "obs.not_ready",
                "OBS adapter is not ready",
                true,
            ));
        }

        let (request_type, request_data) = match command.capability().as_str() {
            "scene.list.read" => ("GetSceneList", json!({})),
            "scene.switch" => {
                let scene_name = command
                    .input()
                    .get("scene_name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .ok_or_else(|| {
                        adapter_error(
                            "obs.invalid_scene_name",
                            "scene.switch requires a non-empty scene_name string",
                            false,
                        )
                    })?;
                ("SetCurrentProgramScene", json!({"sceneName": scene_name}))
            }
            _ => {
                return Err(adapter_error(
                    "obs.unsupported_capability",
                    "OBS adapter does not implement this capability",
                    false,
                ));
            }
        };

        let output = self.execute_request(request_type, request_data, command.request_id())?;
        let output = if request_type == "GetSceneList" {
            let response = crate::ObsRequestResponse {
                request_type: request_type.into(),
                request_id: command.request_id().to_string(),
                success: true,
                code: 100,
                comment: None,
                response_data: output,
            };
            let scenes = parse_scene_list(&response)
                .map_err(|error| protocol_error("obs.invalid_scene_list", error))?;
            json!({
                "scenes": scenes.into_iter().map(|scene| json!({
                    "name": scene.name,
                    "uuid": scene.uuid
                })).collect::<Vec<_>>()
            })
        } else {
            output
        };

        Ok(IntegrationResponse::new(command.request_id(), output))
    }
}

fn normalize_event_now(
    message: &ObsMessage,
    workspace_id: Id,
) -> Result<Option<EventEnvelope>, IntegrationError> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| adapter_error("obs.clock_error", &error.to_string(), false))?
        .as_millis();
    let timestamp = i64::try_from(timestamp)
        .map_err(|error| adapter_error("obs.invalid_timestamp", &error.to_string(), false))?;
    normalize_event(message, workspace_id, timestamp)
        .map_err(|error| protocol_error("obs.invalid_event", error))
}

fn read_protocol_message(socket: &mut ObsSocket) -> Result<ObsMessage, IntegrationError> {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                return parse_message(text.as_str())
                    .map_err(|error| protocol_error("obs.invalid_message", error));
            }
            Ok(Message::Ping(payload)) => socket
                .send(Message::Pong(payload))
                .map_err(|error| adapter_error("obs.websocket_io", &error.to_string(), true))?,
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => {
                return Err(adapter_error(
                    "obs.connection_closed",
                    "OBS closed the WebSocket connection",
                    true,
                ));
            }
            Ok(Message::Binary(_)) => {
                return Err(adapter_error(
                    "obs.unsupported_frame",
                    "OBS sent a binary frame while JSON text mode is active",
                    false,
                ));
            }
            Ok(Message::Frame(_)) => {}
            Err(error) => {
                return Err(adapter_error("obs.websocket_io", &error.to_string(), true));
            }
        }
    }
}

fn write_protocol_message(
    socket: &mut ObsSocket,
    message: &ObsMessage,
) -> Result<(), IntegrationError> {
    let raw = serde_json::to_string(message)
        .map_err(|error| adapter_error("obs.serialize_failed", &error.to_string(), false))?;
    socket
        .send(Message::Text(raw.into()))
        .map_err(|error| adapter_error("obs.websocket_io", &error.to_string(), true))
}

fn set_socket_timeouts(socket: &mut ObsSocket) -> Result<(), IntegrationError> {
    let stream = socket.get_mut();
    let result = (|| -> std::io::Result<()> {
        match stream {
            MaybeTlsStream::Plain(stream) => {
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                stream.set_write_timeout(Some(IO_TIMEOUT))
            }
            MaybeTlsStream::Rustls(stream) => {
                stream.get_ref().set_read_timeout(Some(IO_TIMEOUT))?;
                stream.get_ref().set_write_timeout(Some(IO_TIMEOUT))
            }
            _ => Ok(()),
        }
    })();
    result.map_err(|error| adapter_error("obs.timeout_setup_failed", &error.to_string(), false))
}

fn adapter_error(code: &str, message: &str, retryable: bool) -> IntegrationError {
    IntegrationError::new(code, message, retryable)
        .expect("OBS adapter error metadata must satisfy the integration contract")
}

fn protocol_error(code: &str, error: ObsError) -> IntegrationError {
    adapter_error(code, &error.to_string(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_endpoint_scheme() {
        assert!(ObsAdapterConfig::new("ws://127.0.0.1:4455", None, 33).is_ok());
        assert!(ObsAdapterConfig::new("wss://obs.example.test:4455", None, 33).is_ok());
        assert!(ObsAdapterConfig::new("http://127.0.0.1:4455", None, 33).is_err());
    }

    #[test]
    fn advertises_only_implemented_capabilities() {
        let adapter =
            ObsAdapter::new(ObsAdapterConfig::new("ws://127.0.0.1:4455", None, 33).unwrap())
                .unwrap();
        let capabilities = adapter
            .capabilities()
            .iter()
            .map(Capability::as_str)
            .collect::<Vec<_>>();
        assert_eq!(capabilities, vec!["scene.list.read", "scene.switch"]);
        assert_eq!(adapter.state(), IntegrationState::Stopped);
    }
}
