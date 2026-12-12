# Roadmap and Acceptance Criteria

## 1. Delivery strategy

Build a reliable vertical slice before expanding breadth. Dates are intentionally omitted until scope, team capacity, and prototype results are known.

## Phase 0 — Specification and technical validation

Deliverables:
- Product and architecture baseline.
- Desktop shell prototype.
- Rust core host proof of concept.
- SQLite persistence and migration proof.
- OBS WebSocket v5 protocol foundation: message validation, authentication handshake construction, request/response parsing, and event normalization.
- Live OBS WebSocket transport and connection spike.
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
- OBS WebSocket connection, authentication, and health status.
- Stream status and scene listing/control where supported.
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
