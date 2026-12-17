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
    collections::{HashSet, VecDeque},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tungstenite::{
    client::IntoClientRequest, client_tls_with_config, stream::MaybeTlsStream, Message, WebSocket,
};

type ObsSocket = WebSocket<MaybeTlsStream<TcpStream>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(100);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(7);
const EVENT_QUEUE_CAPACITY: usize = 256;

/// Shared bounded storage for unacknowledged OBS events.
///
/// The socket worker waits without holding the queue lock when capacity is
/// exhausted. Acknowledgement wakes it so socket reads can resume. Shutdown
/// also wakes waiters, keeping adapter stop responsive under backpressure.
struct BoundedEventQueue {
    events: Mutex<VecDeque<EventEnvelope>>,
    capacity: usize,
    changed: Condvar,
    shutdown: AtomicBool,
}

impl BoundedEventQueue {
    fn new(capacity: usize) -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
            capacity,
            changed: Condvar::new(),
            shutdown: AtomicBool::new(false),
        }
    }

    fn push(&self, event: EventEnvelope) -> bool {
        let Ok(mut events) = self.events.lock() else {
            return false;
        };
        while events.len() >= self.capacity && !self.shutdown.load(Ordering::Acquire) {
            let Ok((next, _)) = self.changed.wait_timeout(events, EVENT_POLL_INTERVAL) else {
                return false;
            };
            events = next;
        }
        if self.shutdown.load(Ordering::Acquire) {
            return false;
        }
        events.push_back(event);
        true
    }

    fn peek(&self, limit: usize) -> Vec<EventEnvelope> {
        self.events
            .lock()
            .map(|events| events.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }

    fn acknowledge(&self, event_ids: &[Id]) -> Result<(), IntegrationError> {
        let mut unique = HashSet::new();
        if event_ids.iter().any(|id| !unique.insert(*id)) {
            return Err(adapter_error(
                "obs.duplicate_ack_id",
                "Acknowledgement contains duplicate event IDs",
                false,
            ));
        }
        let mut events = self.events.lock().map_err(|_| {
            adapter_error(
                "obs.event_queue_poisoned",
                "OBS event queue lock was poisoned",
                false,
            )
        })?;
        if event_ids
            .iter()
            .any(|id| !events.iter().any(|event| event.id() == *id))
        {
            return Err(adapter_error(
                "obs.unknown_ack_id",
                "Acknowledgement contains an event ID that is not pending",
                false,
            ));
        }
        events.retain(|event| !unique.contains(&event.id()));
        drop(events);
        self.changed.notify_all();
        Ok(())
    }

    fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.changed.notify_all();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.events.lock().map(|events| events.len()).unwrap_or(0)
    }
}

enum WorkerCommand {
    Execute {
        request_type: String,
        request_data: Value,
        request_id: Id,
        response: Sender<Result<Value, IntegrationError>>,
    },
    Stop(Sender<()>),
}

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
    state: Arc<Mutex<IntegrationState>>,
    command_sender: Option<Sender<WorkerCommand>>,
    event_queue: Arc<BoundedEventQueue>,
    worker: Option<JoinHandle<()>>,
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
            state: Arc::new(Mutex::new(IntegrationState::Stopped)),
            command_sender: None,
            event_queue: Arc::new(BoundedEventQueue::new(EVENT_QUEUE_CAPACITY)),
            worker: None,
        })
    }

    /// Returns a non-consuming view of retained events. Events remain in the
    /// bounded queue until the host explicitly acknowledges their IDs.
    pub fn pending_events(&mut self, limit: usize) -> Vec<EventEnvelope> {
        self.event_queue.peek(limit)
    }

    pub fn acknowledge_events(&mut self, event_ids: &[Id]) -> Result<(), IntegrationError> {
        self.event_queue.acknowledge(event_ids)
    }

    fn set_state(&self, next: IntegrationState) {
        set_shared_state(&self.state, next);
    }

    fn connect_and_identify(&self) -> Result<ObsSocket, IntegrationError> {
        let request = self
            .config
            .endpoint
            .as_str()
            .into_client_request()
            .map_err(|error| adapter_error("obs.invalid_endpoint", &error.to_string(), false))?;
        let uri = request.uri();
        let host = uri.host().ok_or_else(|| {
            adapter_error("obs.invalid_endpoint", "OBS endpoint has no host", false)
        })?;
        let port = uri.port_u16().unwrap_or_else(|| {
            if uri.scheme_str() == Some("wss") {
                443
            } else {
                80
            }
        });
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let addresses = (host, port)
            .to_socket_addrs()
            .map_err(|error| adapter_error("obs.resolve_failed", &error.to_string(), true))?;

        let mut last_connect_error = None;
        let mut tcp_stream = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(stream) => {
                    tcp_stream = Some(stream);
                    break;
                }
                Err(error) => last_connect_error = Some(error),
            }
        }
        let tcp_stream = tcp_stream.ok_or_else(|| {
            let message = last_connect_error
                .map(|error| error.to_string())
                .unwrap_or_else(|| "OBS endpoint resolved to no socket addresses".into());
            adapter_error("obs.connect_timeout", &message, true)
        })?;
        tcp_stream
            .set_read_timeout(Some(IO_TIMEOUT))
            .and_then(|()| tcp_stream.set_write_timeout(Some(IO_TIMEOUT)))
            .and_then(|()| tcp_stream.set_nodelay(true))
            .map_err(|error| {
                adapter_error("obs.timeout_setup_failed", &error.to_string(), false)
            })?;

        let (mut socket, _) =
            client_tls_with_config(request, tcp_stream, None, None).map_err(|error| {
                adapter_error("obs.websocket_handshake_failed", &error.to_string(), true)
            })?;
        set_socket_timeouts(&mut socket, IO_TIMEOUT, IO_TIMEOUT)?;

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

    fn request_type_and_data(
        command: &IntegrationCommand,
    ) -> Result<(&'static str, Value), IntegrationError> {
        match command.capability().as_str() {
            "scene.list.read" => Ok(("GetSceneList", json!({}))),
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
                Ok(("SetCurrentProgramScene", json!({"sceneName": scene_name})))
            }
            _ => Err(adapter_error(
                "obs.unsupported_capability",
                "OBS adapter does not implement this capability",
                false,
            )),
        }
    }
}

impl IntegrationAdapter for ObsAdapter {
    fn actions(&self) -> Vec<roktan_integration::IntegrationActionDescriptor> {
        vec![roktan_integration::IntegrationActionDescriptor::new(
            "obs.scene_switch", "Switch program scene", 1,
            Capability::new("scene.switch").expect("static OBS capability is valid"),
            json!({"type":"object","properties":{"scene_name":{"type":"string","minLength":1,"maxLength":100}},"required":["scene_name"],"additionalProperties":false}),
            roktan_integration::IntegrationActionRetrySafety::Idempotent,
        ).expect("static OBS action descriptor is valid")]
    }

    fn descriptor(&self) -> &IntegrationDescriptor {
        &self.descriptor
    }

    fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    fn state(&self) -> IntegrationState {
        self.state
            .lock()
            .map(|state| *state)
            .unwrap_or(IntegrationState::Failed)
    }

    fn start(&mut self, context: IntegrationContext) -> Result<(), IntegrationError> {
        if self.state() != IntegrationState::Stopped {
            return Err(adapter_error(
                "obs.invalid_state",
                "OBS adapter can only be started from the stopped state",
                false,
            ));
        }
        self.set_state(IntegrationState::Starting);
        let socket = match self.connect_and_identify() {
            Ok(socket) => socket,
            Err(error) => {
                self.set_state(IntegrationState::Failed);
                return Err(error);
            }
        };

        let (command_sender, command_receiver) = mpsc::channel();
        let event_queue = Arc::new(BoundedEventQueue::new(EVENT_QUEUE_CAPACITY));
        self.event_queue = Arc::clone(&event_queue);
        let state = Arc::clone(&self.state);
        let workspace_id = context.workspace_id();
        self.set_state(IntegrationState::Ready);
        let worker = match thread::Builder::new()
            .name("roktan-obs-events".into())
            .spawn(move || {
                run_worker(socket, workspace_id, command_receiver, event_queue, state);
            }) {
            Ok(worker) => worker,
            Err(error) => {
                self.set_state(IntegrationState::Failed);
                return Err(adapter_error(
                    "obs.worker_start_failed",
                    &error.to_string(),
                    true,
                ));
            }
        };

        self.command_sender = Some(command_sender);
        self.worker = Some(worker);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), IntegrationError> {
        if self.state() == IntegrationState::Stopped {
            return Ok(());
        }
        self.set_state(IntegrationState::Stopping);

        self.event_queue.shutdown();
        if let Some(sender) = self.command_sender.take() {
            let (ack_sender, ack_receiver) = mpsc::channel();
            if sender.send(WorkerCommand::Stop(ack_sender)).is_ok() {
                let _ = ack_receiver.recv_timeout(COMMAND_TIMEOUT);
            }
        }
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                self.set_state(IntegrationState::Failed);
                return Err(adapter_error(
                    "obs.worker_panicked",
                    "OBS event worker panicked",
                    false,
                ));
            }
        }

        if let Ok(mut events) = self.event_queue.events.lock() {
            events.clear();
        }
        self.set_state(IntegrationState::Stopped);
        Ok(())
    }

    fn execute(
        &mut self,
        command: IntegrationCommand,
    ) -> Result<IntegrationResponse, IntegrationError> {
        if self.state() != IntegrationState::Ready {
            return Err(adapter_error(
                "obs.not_ready",
                "OBS adapter is not ready",
                true,
            ));
        }

        let (request_type, request_data) = Self::request_type_and_data(&command)?;
        let sender = self.command_sender.as_ref().ok_or_else(|| {
            adapter_error(
                "obs.worker_unavailable",
                "OBS event worker is unavailable",
                true,
            )
        })?;
        let (response_sender, response_receiver) = mpsc::channel();
        sender
            .send(WorkerCommand::Execute {
                request_type: request_type.into(),
                request_data,
                request_id: command.request_id(),
                response: response_sender,
            })
            .map_err(|error| adapter_error("obs.worker_unavailable", &error.to_string(), true))?;

        let output = match response_receiver.recv_timeout(COMMAND_TIMEOUT) {
            Ok(result) => result?,
            Err(RecvTimeoutError::Timeout) => {
                return Err(adapter_error(
                    "obs.request_timeout",
                    "OBS did not respond before the command deadline",
                    true,
                ));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(adapter_error(
                    "obs.worker_unavailable",
                    "OBS event worker stopped before responding",
                    true,
                ));
            }
        };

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
                })).collect::<Vec<_>>(),
                "current_program_scene_name": response.response_data
                    .get("currentProgramSceneName")
                    .and_then(Value::as_str)
            })
        } else {
            output
        };

        Ok(IntegrationResponse::new(command.request_id(), output))
    }

    fn reconcile(&mut self, command: IntegrationCommand) -> Result<Option<bool>, IntegrationError> {
        if command.capability().as_str() != "scene.list.read" {
            return Ok(None);
        }
        let desired_scene = command
            .input()
            .get("desired_program_scene_name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| {
                adapter_error(
                    "obs.invalid_reconciliation_target",
                    "scene reconciliation requires desired_program_scene_name",
                    false,
                )
            })?
            .to_owned();
        let response = self.execute(command)?;
        let current_scene = response
            .output()
            .get("current_program_scene_name")
            .and_then(Value::as_str);
        Ok(Some(current_scene == Some(desired_scene.as_str())))
    }

    fn pending_events(&mut self, limit: usize) -> Vec<EventEnvelope> {
        ObsAdapter::pending_events(self, limit)
    }

    fn acknowledge_events(&mut self, event_ids: &[Id]) -> Result<(), IntegrationError> {
        ObsAdapter::acknowledge_events(self, event_ids)
    }
}

fn run_worker(
    mut socket: ObsSocket,
    workspace_id: Id,
    command_receiver: Receiver<WorkerCommand>,
    event_queue: Arc<BoundedEventQueue>,
    state: Arc<Mutex<IntegrationState>>,
) {
    if set_socket_timeouts(&mut socket, EVENT_POLL_INTERVAL, IO_TIMEOUT).is_err() {
        set_shared_state(&state, IntegrationState::Failed);
        return;
    }

    loop {
        if event_queue.shutdown.load(Ordering::Acquire) {
            let _ = socket.close(None);
            set_shared_state(&state, IntegrationState::Stopped);
            return;
        }
        match command_receiver.try_recv() {
            Ok(WorkerCommand::Execute {
                request_type,
                request_data,
                request_id,
                response,
            }) => {
                let result = execute_request_on_worker(
                    &mut socket,
                    &request_type,
                    request_data,
                    request_id,
                    workspace_id,
                    &event_queue,
                );
                let disconnected = result.as_ref().err().is_some_and(|error| {
                    matches!(
                        error.code(),
                        "obs.websocket_io" | "obs.connection_closed" | "obs.request_timeout"
                    )
                });
                let _ = response.send(result);
                if disconnected {
                    set_shared_state(&state, IntegrationState::Failed);
                    return;
                }
            }
            Ok(WorkerCommand::Stop(acknowledge)) => {
                let _ = socket.close(None);
                set_shared_state(&state, IntegrationState::Stopped);
                let _ = acknowledge.send(());
                return;
            }
            Err(TryRecvError::Disconnected) => {
                let _ = socket.close(None);
                set_shared_state(&state, IntegrationState::Stopped);
                return;
            }
            Err(TryRecvError::Empty) => {}
        }

        match try_read_protocol_message(&mut socket) {
            Ok(Some(message)) if message.op == 5 => {
                match normalize_event_now(&message, workspace_id) {
                    Ok(Some(event)) => {
                        if !event_queue.push(event) {
                            set_shared_state(&state, IntegrationState::Stopped);
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => set_shared_state(&state, IntegrationState::Degraded),
                }
            }
            Ok(Some(_)) => set_shared_state(&state, IntegrationState::Degraded),
            Ok(None) => {}
            Err(_) => {
                set_shared_state(&state, IntegrationState::Failed);
                return;
            }
        }
    }
}

fn execute_request_on_worker(
    socket: &mut ObsSocket,
    request_type: &str,
    request_data: Value,
    request_id: Id,
    workspace_id: Id,
    event_queue: &BoundedEventQueue,
) -> Result<Value, IntegrationError> {
    let request_id_text = request_id.to_string();
    let request = build_request(request_type, &request_id_text, request_data)
        .map_err(|error| protocol_error("obs.invalid_request", error))?;
    write_protocol_message(socket, &request)?;

    loop {
        let message = read_protocol_message(socket)?;
        match message.op {
            5 => {
                if let Some(event) = normalize_event_now(&message, workspace_id)? {
                    if !event_queue.push(event) {
                        return Err(adapter_error(
                            "obs.event_ingress_stopped",
                            "OBS event ingestion stopped while applying backpressure",
                            true,
                        ));
                    }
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
                return Ok(response.response_data);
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

fn try_read_protocol_message(
    socket: &mut ObsSocket,
) -> Result<Option<ObsMessage>, IntegrationError> {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                return parse_message(text.as_str())
                    .map(Some)
                    .map_err(|error| protocol_error("obs.invalid_message", error));
            }
            Ok(Message::Ping(payload)) => socket
                .send(Message::Pong(payload))
                .map_err(|error| adapter_error("obs.websocket_io", &error.to_string(), true))?,
            Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => {}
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
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None);
            }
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

fn set_socket_timeouts(
    socket: &mut ObsSocket,
    read_timeout: Duration,
    write_timeout: Duration,
) -> Result<(), IntegrationError> {
    let stream = socket.get_mut();
    let result = (|| -> std::io::Result<()> {
        match stream {
            MaybeTlsStream::Plain(stream) => {
                stream.set_read_timeout(Some(read_timeout))?;
                stream.set_write_timeout(Some(write_timeout))
            }
            MaybeTlsStream::Rustls(stream) => {
                stream.get_ref().set_read_timeout(Some(read_timeout))?;
                stream.get_ref().set_write_timeout(Some(write_timeout))
            }
            _ => Ok(()),
        }
    })();
    result.map_err(|error| adapter_error("obs.timeout_setup_failed", &error.to_string(), false))
}

fn set_shared_state(state: &Mutex<IntegrationState>, next: IntegrationState) {
    if let Ok(mut state) = state.lock() {
        *state = next;
    }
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
    use std::thread;

    fn test_event() -> EventEnvelope {
        EventEnvelope::new(Id::new(), Id::new(), "obs.test", 1, 1, "obs", json!({})).unwrap()
    }

    #[test]
    fn bounded_event_queue_applies_backpressure_and_resumes_after_ack() {
        let queue = Arc::new(BoundedEventQueue::new(1));
        let first = test_event();
        let second = test_event();
        assert!(queue.push(first.clone()));
        assert_eq!(queue.len(), 1);

        let producer_queue = Arc::clone(&queue);
        let producer = thread::spawn(move || producer_queue.push(second.clone()));

        // The second event cannot enter until the first is acknowledged.
        thread::sleep(Duration::from_millis(30));
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.peek(10), vec![first.clone()]);

        queue.acknowledge(&[first.id()]).unwrap();
        assert!(producer.join().unwrap());
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn shutdown_unblocks_a_producer_waiting_on_a_full_queue() {
        let queue = Arc::new(BoundedEventQueue::new(1));
        assert!(queue.push(test_event()));

        let producer_queue = Arc::clone(&queue);
        let (started_sender, started_receiver) = mpsc::channel();
        let producer = thread::spawn(move || {
            started_sender.send(()).unwrap();
            producer_queue.push(test_event())
        });
        started_receiver.recv().unwrap();
        thread::sleep(Duration::from_millis(30));

        queue.shutdown();
        assert!(!producer.join().unwrap());
        assert_eq!(queue.len(), 1, "shutdown must not evict retained events");
    }

    #[test]
    fn rejects_duplicate_acknowledgements_without_removing_events() {
        let queue = BoundedEventQueue::new(2);
        let event = test_event();
        assert!(queue.push(event.clone()));

        assert!(queue.acknowledge(&[event.id(), event.id()]).is_err());
        assert_eq!(queue.peek(10), vec![event]);
    }

    #[test]
    fn validates_endpoint_scheme() {
        assert!(ObsAdapterConfig::new("ws://127.0.0.1:4455", None, 33).is_ok());
        assert!(ObsAdapterConfig::new("wss://obs.example.test:4455", None, 33).is_ok());
        assert!(ObsAdapterConfig::new("http://127.0.0.1:4455", None, 33).is_err());
    }

    #[test]
    fn receives_events_without_waiting_for_a_command() {
        use std::{net::TcpListener, thread, time::Instant};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            socket
                .send(Message::Text(
                    json!({
                        "op": 0,
                        "d": {
                            "obsStudioVersion": "31.0.0",
                            "obsWebSocketVersion": "5.5.0",
                            "rpcVersion": 1
                        }
                    })
                    .to_string()
                    .into(),
                ))
                .unwrap();

            let identify = socket.read().unwrap();
            let identify = parse_message(identify.to_text().unwrap()).unwrap();
            assert_eq!(identify.op, 1);

            socket
                .send(Message::Text(
                    json!({"op": 2, "d": {"negotiatedRpcVersion": 1}})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            socket
                .send(Message::Text(
                    json!({
                        "op": 5,
                        "d": {
                            "eventType": "CurrentProgramSceneChanged",
                            "eventData": {"sceneName": "Live"}
                        }
                    })
                    .to_string()
                    .into(),
                ))
                .unwrap();

            let _ = socket.read();
        });

        let mut adapter =
            ObsAdapter::new(ObsAdapterConfig::new(format!("ws://{address}"), None, 33).unwrap())
                .unwrap();
        adapter.start(IntegrationContext::new(Id::new())).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        let events = loop {
            let events = adapter.pending_events(100);
            if !events.is_empty() {
                break events;
            }
            assert!(Instant::now() < deadline, "OBS event was not received");
            thread::sleep(Duration::from_millis(10));
        };

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type(), "obs.scene.program_changed");
        assert_eq!(events[0].payload()["sceneName"], "Live");
        assert_eq!(
            adapter.pending_events(100),
            events,
            "peek must not consume events"
        );
        assert!(adapter.acknowledge_events(&[Id::new()]).is_err());
        assert_eq!(
            adapter.pending_events(100),
            events,
            "invalid ACK must retain events"
        );
        adapter.acknowledge_events(&[events[0].id()]).unwrap();
        assert!(
            adapter.pending_events(100).is_empty(),
            "ACK must remove the event"
        );

        adapter.stop().unwrap();
        server.join().unwrap();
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
