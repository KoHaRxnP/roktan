# Roadmap and Acceptance Criteria

## 1. Delivery strategy

Build a reliable vertical slice before expanding breadth. Dates are intentionally omitted until scope, team capacity, and prototype results are known.

## Phase 0 — Specification and technical validation

Deliverables:
- Product and architecture baseline.
- Desktop shell prototype.
- Rust core host proof of concept.
- SQLite persistence and migration proof.
- OBS connection spike.
- Event normalization prototype.
- Packaging and signing investigation.
- Threat model for plugin and remote-control boundaries.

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
- Integration registry, lifecycle supervision, and health reporting.
- OBS connection and health status.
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
- Live control room.
- Stream profiles and readiness checks.
- Chat integration for supported providers.
- Recording references and event markers.
- Initial avatar adapter contracts.
- Basic automation triggers and safe actions.

Acceptance:
- A creator can prepare and monitor a supported live session.
- Live state is not represented as current when stale or unknown.
- Chat/provider outages are isolated from stream controls.
- Automation can be paused and inspected.

## Phase 3 — Creator Workflow

Deliverables:
- Recording and asset catalog.
- Session-to-recording relationships.
- Highlight review and clip metadata.
- Export/handoff workflows.
- Project and task management.
- Initial Insights views with source definitions.

Acceptance:
- A recording can be traced to its source session.
- A clip can be traced to its recording and source range.
- Export does not destroy or overwrite source material.
- Analytics show source, time range, and known data gaps.

## Phase 4 — Intelligence and Advanced Automation

Deliverables:
- Context retrieval with permission filtering.
- Provider abstraction for local/cloud models.
- Planning and tool gateway.
- Risk-tiered confirmation.
- Outcome verification.
- Workflow editor, dry run, execution history.

Acceptance:
- AI cannot bypass normal authorization.
- Untrusted chat/plugin content cannot override policy.
- External publication requires human confirmation.
- A tool action is reported successful only after verification.
- AI/provider outage leaves core functionality usable.

## Phase 5 — Web and Collaboration

Deliverables:
- Web workspace.
- Team membership and roles.
- Project collaboration.
- Remote synchronization.
- Audit and access management.

Acceptance:
- Local work remains usable during network outage.
- Conflicts have documented domain-specific resolution.
- Revoked members lose access according to defined propagation rules.
- Sync status and errors are visible.

## Phase 6 — Mobile and Ecosystem

Deliverables:
- Mobile companion.
- Secure device pairing.
- Remote status and approved controls.
- Plugin SDK and developer tools.
- Sandboxed plugin runtime.
- Plugin catalog and compatibility metadata.

Acceptance:
- Pairing is explicit and revocable.
- Remote operations use narrow permissions.
- Plugin resource limits and host permissions are enforced.
- Plugin failure cannot compromise core live operation.

## 2. Cross-phase quality gates

Every release must consider:
- Unit, integration, contract, and end-to-end tests.
- Failure injection and restart recovery.
- Database migration and export compatibility.
- Security and permission review.
- Performance and resource measurements.
- Accessibility and localization readiness.
- Packaging, signing, and update recovery.
- Documentation for user-visible behavior.

## 3. MVP definition

MVP is reached when Phase 1 acceptance criteria are met and a creator can reliably use Roktan as a local companion to an existing OBS-based workflow. The MVP does not require AI, a marketplace, a native video editor, or all platform clients.

## 4. Prioritization rule

Prioritize work by:
1. Live reliability and user trust.
2. Core data and integration contracts.
3. A complete end-to-end creator workflow.
4. Extensibility and ecosystem readiness.
5. Convenience and breadth.

Do not add feature breadth at the expense of reliability, security, or data portability.
