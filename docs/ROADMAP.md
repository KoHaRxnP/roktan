# Roadmap and Acceptance Criteria

## 1. Delivery strategy

Build a reliable vertical slice before expanding breadth. Dates are intentionally omitted until scope, team capacity, and prototype results are known.

## Phase 0 — Specification and technical validation

Deliverables:
- Product and architecture baseline.
- Desktop shell prototype.
- Rust core host proof of concept.
- SQLite persistence and migration proof.
- OBS WebSocket v5 protocol and synchronous adapter vertical slice: message validation, authentication handshake, live connection, scene listing, and scene switching.
- Durable OBS event-journal handoff, bounded buffering/backpressure, reconnection, and live-instance verification.
- Packaging/signing investigation and plugin threat model.

Exit criteria:
- Key technical risks documented with evidence.
- A local desktop process can connect to OBS and report state.
- A persisted event can be queried after restart.
- Architecture decisions are recorded.

## Phase 1 — Core Desktop Foundation

Deliverables:
- Workspace creation and local persistence.
- Desktop navigation and settings.
- Core command/query boundary.
- Integration adapter contracts and capability identifiers.
- Integration registry, lifecycle supervision, panic isolation, and health reporting.
- OBS WebSocket health status and continuous event ingestion.
- Stream status and scene listing/control where supported (initial synchronous scene-list and scene-switch support exists).
- SQLite event journal with ordered checkpoint reads.
- In-process event fan-out after durable ingestion.
- Diagnostics and structured error handling.

Acceptance:
- A user can create and reopen a workspace.
- OBS disconnection is visible and recoverable.
- A supported scene operation returns a truthful result.
- Events survive application restart.
- Core controls remain available without cloud or AI.
- Integration failure does not crash the application.

## Phase 2 — Live Experience

Deliverables:
- Live control room and stream readiness checks.
- Chat integrations for supported providers.
- Recording references and event markers.
- Initial avatar adapter contracts.
- Basic automation triggers and safe actions.

Acceptance:
- A creator can prepare and monitor a supported live session.
- Live state is not represented as current when stale or unknown.
- Provider outages are isolated from stream controls.
- Automation can be paused and inspected.

## Phase 3 — Creator Workflow

Deliverables:
- Recording and asset catalog.
- Session-to-recording relationships.
- Highlight review and clip metadata.
- Export/handoff workflows.
- Project/task management and source-aware insights.

Acceptance:
- Recordings and clips retain source provenance.
- Export does not destroy or overwrite source material.
- Analytics show source, time range, and known data gaps.

## Phase 4 — Intelligence and Advanced Automation

Deliverables:
- Permission-filtered context retrieval.
- Local/cloud model provider abstraction.
- Planning, tool gateway, risk-tiered confirmation, and verification.
- Workflow editor, dry run, and execution history.

Acceptance:
- AI cannot bypass normal authorization.
- Untrusted chat/plugin content cannot override policy.
- External publication requires human confirmation.
- Tool actions are reported successful only after verification.
- AI/provider outage leaves core functionality usable.

## Phase 5 — Web and Collaboration

Deliverables:
- Web workspace, team roles, collaboration, remote synchronization, audit.

Acceptance:
- Local work remains usable during network outage.
- Conflicts have domain-specific resolution.
- Revoked members lose access according to defined propagation rules.
- Sync status and errors are visible.

## Phase 6 — Mobile and Ecosystem

Deliverables:
- Mobile companion and secure device pairing.
- Remote status and approved controls.
- Plugin SDK, sandbox runtime, and catalog.

Acceptance:
- Pairing is explicit and revocable.
- Remote operations use narrow permissions.
- Plugin resource limits and host permissions are enforced.
- Plugin failure cannot compromise core live operation.

## 2. Cross-phase quality gates

Every release must consider tests, failure/restart recovery, migration/export compatibility, security review, performance, accessibility, localization, packaging, and user-facing documentation.

## 3. MVP definition

MVP is reached when Phase 1 acceptance criteria are met and a creator can reliably use Roktan as a local companion to an existing OBS-based workflow. AI, a marketplace, a native video editor, and all platform clients are not MVP requirements.

## 4. Prioritization

Prioritize live reliability and trust, core data/integration contracts, complete creator workflows, extensibility, then convenience. Do not trade reliability, security, or data portability for feature breadth.


## 5. Current implementation snapshot

The Rust workspace currently includes an OBS WebSocket v5 adapter with synchronous connection and authentication, plus scene-list and program-scene-switch commands. Protocol and adapter unit tests run in CI.

The following OBS work remains before treating the integration as production-ready:
- Verify handshake and scene operations against a running OBS instance.
- Move event reception to a continuously running, supervised event pump.
- Hand normalized events to the durable event-ingestion path (application use case and SQLite idempotent append are now implemented; runtime polling orchestration remains to be wired into the host).
- Define bounded connection establishment, reconnect/backoff, and stale-state behavior.


The OBS adapter now owns its WebSocket on a dedicated background thread. It receives supported OBS events while idle, and command execution is serialized through that same worker. The integration contract and runtime now expose `pending_events` (non-consuming, limited reads) and `acknowledge_events` (ID-validated removal). The OBS adapter retains events until acknowledged; invalid or duplicate ACK IDs do not remove events. The application use case now pulls pending events through the runtime source port, journals them, and acknowledges only after successful ingestion. SQLite append retries with the same event ID and content return the original sequence; content collisions are rejected. The host still needs to schedule/poll this use case as part of its runtime loop. The transport channel remains in-memory and unbounded, so bounded buffering/backpressure, reconnect/backoff, and live OBS verification remain outstanding.
