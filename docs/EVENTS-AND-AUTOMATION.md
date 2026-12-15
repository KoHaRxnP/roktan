# Event System and Automation

## 1. Purpose

The event system connects modules and integrations without coupling their internal implementations. It supports live status updates, durable history, analytics, automation, and contextual intelligence.

## 2. Event envelope

Every normalized event should carry a common envelope:

```ts
interface EventEnvelope<TPayload = unknown> {
  id: string;
  type: string;
  schemaVersion: number;
  occurredAt: string;
  receivedAt: string;
  workspaceId: string;
  source: {
    kind: "core" | "integration" | "plugin" | "user";
    id: string;
    provider?: string;
  };
  correlationId?: string;
  causationId?: string;
  sessionId?: string;
  payload: TPayload;
  privacyClass: "public" | "workspace" | "private";
}
```

Payload schemas are event-specific and versioned. Consumers must reject unsupported schema versions safely.

## 3. Event categories

Examples:
- Stream lifecycle: `stream.started`, `stream.ended`, `stream.state_changed`.
- Scene operations: `scene.changed`, `scene.switch_requested`.
- Chat: `chat.message_received`, `chat.moderation_signal`.
- Recording: `recording.started`, `recording.completed`.
- Content: `highlight.suggested`, `clip.created`, `asset.imported`.
- Workspace: `workspace.member_changed`, `project.updated`.
- Automation: `automation.started`, `automation.action_completed`, `automation.failed`.

Event names are stable contracts. Provider-specific raw events may be retained as adapter diagnostics where permitted, but should not leak provider-specific assumptions into every consumer.

## 4. Delivery semantics

Do not promise global exactly-once delivery. A practical design is:
- Durable acceptance into a local event journal.
- At-least-once delivery to recoverable consumers where required.
- Stable event IDs and idempotent handlers.
- Consumer checkpoints.
- Bounded retry with backoff.
- Dead-letter or quarantine handling for repeatedly failing events.
- Explicit ordering scope, normally per source or session rather than global.

UI notifications may be best-effort and reconstructed from durable state. Critical state transitions must not rely only on transient UI messages.

### Adapter acknowledgement boundary

Integration adapters expose a non-consuming `pending_events(limit)` view and an `acknowledge_events(event_ids)` operation. The host must persist pending events before acknowledging their IDs. Adapters must reject duplicate or unknown acknowledgement IDs without partially removing the requested set. This contract is implemented in the integration/runtime crates and the OBS adapter. The application-level `IngestIntegrationEvents` use case now reads through an `IntegrationEventSource` port, appends each event to the journal, then acknowledges its ID. SQLite append is idempotent for identical event IDs and contents and rejects content collisions. The host still needs to schedule this use case in its runtime loop. This improves durable handoff but does not make the OBS worker-to-adapter channel persistent across process failure. The worker-to-adapter queue is now bounded to 256 unacknowledged events. The socket worker waits when the queue is full and resumes after acknowledgement; shutdown wakes the wait. Interleaved events received during command-response handling use the same retained queue. This queue is in-memory and does not survive process failure, so journal ingestion remains necessary for durable handoff.

## 5. Command versus event

A command requests an operation; an event records something that happened.

Examples:
- Command: `scene.switch` with target scene.
- Event: `scene.changed` with the resulting active scene.
- Command: `recording.start`.
- Event: `recording.started`.

A successful command acknowledgement does not necessarily mean the external system completed the operation. Where possible, wait for and correlate the resulting state event.

## 6. Automation model

An automation consists of:
- Trigger: event, schedule, or manual invocation.
- Conditions: predicates over authorized event/context data.
- Actions: declared operations with schemas and required capabilities.
- Policy: permissions, confirmation, rate limits, and resource budget.
- Execution history: inputs, outcomes, errors, and timing.

```mermaid
flowchart LR
  T["Trigger"] --> C["Conditions"]
  C -->|match| P["Policy & Permission Check"]
  C -->|no match| S["Skip + Record"]
  P -->|allowed| A["Action Execution"]
  P -->|confirmation required| H["Human Approval"]
  H -->|approved| A
  H -->|denied| S
  A --> V["Verify Result"]
  V --> R["Record Outcome"]
```

### Current implementation status

The first persisted automation slice is implemented in the Rust domain, application, SQLite, host, and Tauri desktop layers:

- Rules are scoped to a workspace and stored in SQLite.
- The trigger currently matches one exact normalized event type.
- The currently supported action is a typed OBS program-scene switch.
- The desktop UI can create rules and enable or disable them.
- The UI currently offers the normalized OBS stream-state event, which is emitted by the existing OBS adapter.

Event evaluation and the first action dispatcher are now active in the host ingestion loop. After an OBS event is journaled and acknowledged, the host loads enabled rules for that event's workspace, matches the normalized event type exactly, and dispatches the typed OBS scene-switch action through the integration runtime's declared `scene.switch` capability. Action failures are surfaced in the OBS status error field; the triggering event remains in the journal. A direct scene-change → scene-switch rule is rejected to prevent the obvious self-triggering loop.

Execution history is persisted in SQLite with a unique `(workspace_id, rule_id, event_id)` key. A run is claimed before dispatch and transitions from `running` to `succeeded` or `failed`; duplicate deliveries cannot execute the same rule/event pair twice. The desktop UI exposes the latest 100 runs, including failure messages.

Automation processing now has a durable per-workspace journal checkpoint. The host loads the last completed sequence on startup, replays journal entries in order, and advances the checkpoint only after every matching rule has either completed or had its failure durably recorded. This closes the adapter-ACK-to-automation gap: an event acknowledged before a crash remains available in the journal and is reconsidered after restart. Replayed events are protected by the unique rule/event claim. If the process crashes after a claim but before the external action outcome is known, the run remains `running`. On the next host startup, all remaining `running` records for that workspace are marked `interrupted`, with an explicit unknown-outcome diagnostic and a completion timestamp. They are not blindly re-executed because the side effect may already have occurred. The unique rule/event claim remains in place, so replay cannot silently dispatch the same action again. The desktop history displays `INTERRUPTED` distinctly from ordinary action failures. Payload conditions, approval policies, rate limits, bounded retries, and generalized loop protection remain future work.

## 7. Safety and reliability controls

- Every action declares its side-effect category.
- High-impact actions require confirmation.
- Each execution has a maximum duration and action count.
- Re-entrant loops and event storms are bounded.
- Retries require idempotency or an explicit duplicate-risk policy.
- Users can pause all automations immediately.
- Dry-run mode is available for supported actions.
- Secrets are referenced through a credential broker, not copied into workflow payloads.
- Execution logs redact sensitive values.

## 8. Scheduling

Scheduled workflows must define timezone behavior, daylight-saving handling, missed-run policy, and duplicate prevention. A local-only schedule runs only while the desktop runtime is available unless a cloud scheduler is explicitly configured.

## 9. Observability

Each execution records:
- Automation and version.
- Trigger event ID or schedule occurrence.
- Start/end timestamps.
- Action sequence and outcomes.
- Retry count.
- Permission and confirmation decisions.
- Safe diagnostic details.

Logs must not include full private chat content or credentials by default.
