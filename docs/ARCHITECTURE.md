# System Architecture

## 1. Architectural overview

Roktan uses a modular, layered architecture with a local desktop runtime and optional cloud services. The same domain concepts and versioned contracts are shared across Desktop, Web, Mobile, and plugins.

The architecture separates latency-sensitive live operation from background work, remote services, AI, and third-party extensions.

```mermaid
flowchart TB
  subgraph Experience["Experience Layer"]
    D["Desktop App"]
    W["Web App"]
    M["Mobile App"]
  end
  subgraph Workspace["Workspace Layer"]
    WS["Workspace & Projects"]
    AS["Assets & Content"]
    ID["Identity & Permissions"]
  end
  subgraph Intelligence["Intelligence Layer"]
    CTX["Context Engine"]
    MEM["Memory / Knowledge"]
    PLAN["Planner"]
    TOOL["Tool Gateway"]
    VER["Verification"]
  end
  subgraph Automation["Automation Layer"]
    EVT["Event Router"]
    WF["Workflow Runtime"]
    SCH["Scheduler"]
  end
  subgraph Integration["Integration Layer"]
    OBS["OBS Adapter"]
    STR["Streaming Adapters"]
    AV["Avatar Adapters"]
    EXT["External Services"]
  end
  subgraph Core["Core Platform"]
    DOM["Domain Services"]
    DB["Local / Remote Persistence"]
    BUS["Internal Contracts"]
    SEC["Security & Audit"]
  end
  D --> Workspace
  W --> Workspace
  M --> Workspace
  Workspace --> Core
  Intelligence --> Core
  Automation --> Core
  Integration --> Automation
  Integration --> Core
```

## 2. Deployment topology

### Local desktop runtime

The desktop application hosts or supervises local capabilities:

- UI process.
- Core application service.
- Local database and asset index.
- Integration workers.
- Event journal and automation runtime.
- Optional local inference and media-processing workers.

The UI MUST NOT directly own integration protocol state or long-running media tasks. Those belong to supervised services with explicit lifecycle and error reporting.

### Cloud services

Cloud services are optional and may provide:

- Account and team synchronization.
- Remote workspace access.
- Shared collaboration state.
- Hosted AI inference.
- Notifications and remote control relay.
- Plugin catalog and update metadata.

A cloud outage MUST NOT prevent local access to already available workspace data or essential live controls.

### Mobile

Mobile is a companion client. It uses authenticated APIs or a secure local pairing channel for remote status and permitted controls. It is not assumed to have direct access to desktop-local media or devices.

## 3. Runtime boundaries

Recommended logical processes:

1. **UI process:** presentation, user input, view state.
2. **Core host:** domain commands, authorization, persistence coordination.
3. **Integration workers:** external protocols and device-specific operations.
4. **Automation worker:** event subscriptions and workflow execution.
5. **Media workers:** bounded media inspection/transcoding tasks.
6. **AI worker/gateway:** context assembly and model-provider calls.

These may initially run in fewer OS processes, but their interfaces and failure boundaries should remain explicit.

## 4. Command and query model

Use explicit commands for state changes and queries for reads.

A command should include:

- Command identifier.
- Actor and workspace context.
- Target resource.
- Requested operation.
- Idempotency key when retry is possible.
- Deadline or timeout policy.
- Authorization context.

A command result should include a stable outcome category, affected resource identifiers, and diagnostic context safe for display.

Queries should not mutate state. Long-running operations should return an operation identifier and expose progress/status separately.

## 5. Data flow

### Live event flow

```mermaid
sequenceDiagram
  participant Source as OBS / Platform
  participant Adapter as Integration Adapter
  participant Core as Core Event Ingress
  participant Journal as Event Journal
  participant Router as Event Router
  participant UI as Desktop UI
  participant Flow as Automation Runtime
  Source->>Adapter: External event
  Adapter->>Core: Normalize + validate
  Core->>Journal: Persist accepted event
  Journal-->>Router: Publish event reference
  Router-->>UI: Update live view
  Router-->>Flow: Evaluate subscriptions
  Flow->>Core: Authorized action command
  Core-->>Flow: Result
```

The event journal is the durable record. The current Rust foundation provides a SQLite-backed journal with monotonically increasing insertion sequences and checkpoint reads, plus an in-process best-effort fan-out router. Event ingestion persists before notifying subscribers. A process crash between persistence and notification can therefore be recovered by replaying from a journal checkpoint. The in-process router is not a distributed delivery mechanism and does not claim exactly-once processing.

### OBS adapter

The `roktan-obs` crate now includes a synchronous WebSocket v5 adapter. It performs the Hello → Identify → Identified handshake, supports the OBS SHA-256 challenge-response authentication flow, and implements the `scene.list.read` and `scene.switch` capabilities through `GetSceneList` and `SetCurrentProgramScene`. Socket read/write timeouts are applied after the WebSocket connection is established. OBS events encountered while waiting for a request response are normalized into Roktan `EventEnvelope` values and queued on the adapter.

The adapter now runs a dedicated background worker that continuously polls the WebSocket, forwards normalized events through the integration contract, and serializes scene commands through the same socket owner. `IntegrationRuntime::pending_events` exposes a non-consuming view of buffered events, and `acknowledge_events` removes only explicitly acknowledged IDs. This separates observation from removal so a host can persist an event before acknowledging it. The application use case now reads pending events through the runtime port, appends each event to the SQLite journal, and acknowledges its ID only after ingestion succeeds. SQLite append is idempotent for identical event IDs and contents, and rejects ID reuse with different contents. Subscriber notification remains at-least-once across a crash between publish and adapter ACK; consumers must deduplicate by event ID where needed. Worker-to-adapter event buffering is now bounded to 256 unacknowledged events. When full, the socket worker waits on a condition variable and resumes after host acknowledgement; shutdown wakes the wait, and the same queue is used while processing command responses so interleaved events are retained. This is in-memory buffering, not durable storage across process failure. Automatic reconnection policy and an explicit timeout around initial TCP/WebSocket connection remain pending. A mock WebSocket server verifies unsolicited event reception; the adapter has not yet been verified against a running OBS instance.

## 6. Failure isolation

- AI provider failures MUST NOT block live controls.
- Cloud synchronization failures MUST queue or defer sync without losing local writes.
- Plugin crashes MUST be contained and surfaced as plugin health failures.
- A malformed external event MUST be rejected or quarantined without crashing the event router.
- Media processing MUST use bounded resource budgets and cancellation.
- Automation loops MUST have execution limits and loop detection.
- UI rendering failures SHOULD not corrupt domain state.

## 7. Storage boundaries

- Local database: workspace metadata, configuration, event journal metadata, automation definitions, local references.
- Asset storage: files or managed asset blobs, with content hashes and metadata.
- Remote database: synchronized workspace metadata and collaboration state.
- Object storage: optional remote media assets, governed by explicit upload policy.

Large media files should not be stored as ordinary relational database blobs by default.

## 8. Technology candidates

| Concern | Candidate | Notes |
|---|---|---|
| Core services | Rust | Strong fit for native runtime and resource control |
| Desktop shell | Tauri | Candidate; validate media/device integration constraints |
| UI | TypeScript + React | Shared UI skills and ecosystem |
| Web | React + TypeScript | Shared domain contracts, browser-specific UI |
| Mobile | React Native | Candidate; validate native pairing and background limits |
| Local database | SQLite | Transactions, migrations, local-first operation |
| Server database | PostgreSQL | Team and synchronization workloads |
| Media | FFmpeg | Use as a supervised external tool/library with licensing review |
| GPU | wgpu | Candidate for custom rendering/compute needs |
| API | HTTP + WebSocket | Explicit versioning and authentication |
| AI | Provider abstraction | Local and cloud providers behind one policy boundary |

Technology choices remain provisional until a vertical-slice prototype validates performance, packaging, licensing, and platform support.

## 9. Architectural quality attributes

Architecture reviews must evaluate:

- Live-path latency and jitter.
- Recovery after process restart.
- Event delivery semantics.
- Data migration and export.
- Permission enforcement across local and remote paths.
- Plugin isolation.
- Offline behavior.
- Observability without excessive data collection.
- Cross-platform packaging and update safety.
