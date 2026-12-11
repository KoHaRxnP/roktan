# Product Requirements

## 1. Product definition

R oktan is a hybrid creator platform for live and recorded content workflows. It provides a shared workspace, desktop live-operation capabilities, web-based management, mobile companion experiences, contextual intelligence, automation, and an extensible integration ecosystem.

## 2. Personas and primary jobs

| Persona | Primary jobs | Important needs |
|---|---|---|
| Independent VTuber | Prepare avatar and stream, go live, engage viewers, publish clips | Avatar integrations, reliable controls, low setup friction |
| Face-cam streamer | Operate scenes, audio, chat, recordings, and overlays | Broad compatibility, efficient controls |
| Video-first creator | Organize projects, assets, edits, and publishing | Asset and project continuity |
| Creator team | Coordinate schedules, roles, assets, and production | Shared workspace, permissions, audit history |
| Plugin developer | Add integrations, triggers, actions, and panels | Stable SDK, docs, test tools, distribution |
| Moderator/editor | Perform delegated tasks safely | Narrow permissions, clear task boundaries |

## 3. Core user journeys

### 3.1 Prepare and start a stream

1. Open a workspace and select a stream project or profile.
2. Review connected services, scenes, audio devices, avatar integrations, and assets.
3. Run a readiness check with actionable diagnostics.
4. Start or observe the stream through the configured integration.
5. R oktan records relevant events and maintains a live session timeline.

The readiness check MUST distinguish blocking issues from warnings. It MUST NOT silently change critical settings.

### 3.2 Operate a live session

1. Observe stream state and essential system health.
2. Switch supported scenes or invoke approved actions.
3. View integrated chat and moderation signals.
4. Trigger approved effects or workflows.
5. Continue essential local operation if cloud or AI services are unavailable.

### 3.3 Convert a stream into content

1. Associate recordings and event markers with a live session.
2. Review highlight candidates and their supporting context.
3. Create an editable clip or export to a specialist editor.
4. Prepare title, description, thumbnail, and platform-specific variants.
5. Track publication references and subsequent performance when available.

AI-generated suggestions are drafts until accepted. Publishing requires explicit authorization.

### 3.4 Understand activity

1. Select a period, channel, project, or content item.
2. Inspect source data, definitions, and known gaps.
3. Compare meaningful trends without implying causation from correlation.
4. Save observations or create follow-up tasks.

### 3.5 Build an automation

1. Select an event or schedule trigger.
2. Add conditions and actions.
3. Review required permissions and possible side effects.
4. Test with sample or dry-run data.
5. Enable, pause, inspect, and revise the automation.

### 3.6 Collaborate

1. Invite a member to a workspace.
2. Assign a role or narrower project permission.
3. Share selected projects and assets.
4. Review activity and revoke access when necessary.

## 4. Functional requirements

### Workspace and identity

- FR-001: Users MUST be able to create and manage personal workspaces.
- FR-002: The domain model MUST support team workspaces and multiple members.
- FR-003: Workspace roles and resource-level permissions MUST be enforceable.
- FR-004: Users MUST be able to export workspace data.

### Integrations and live operation

- FR-010: The desktop application MUST support integration adapters.
- FR-011: The initial integration target SHOULD be OBS Studio through its supported WebSocket interface.
- FR-012: Integration health and connection state MUST be visible.
- FR-013: Live-control operations MUST report success, failure, and timeout distinctly.
- FR-014: The core live-control path MUST not depend on AI or cloud availability.

### Events and automation

- FR-020: The platform MUST normalize supported external events into a versioned event envelope.
- FR-021: Events MUST preserve source identity, timestamps, and correlation context.
- FR-022: Automations MUST support triggers, conditions, actions, enable/disable, and execution history.
- FR-023: Automation execution MUST enforce permissions and idempotency where applicable.

### Content and assets

- FR-030: Recordings, clips, media assets, and projects MUST be linkable to source sessions.
- FR-031: The system MUST preserve provenance for derived content.
- FR-032: Export and handoff to external editors SHOULD be supported before building a full native editor.

### Intelligence

- FR-040: AI features MUST operate only on authorized context.
- FR-041: Tool calls MUST pass through a policy and permission layer.
- FR-042: Consequential actions MUST require confirmation according to configurable policy.
- FR-043: AI outputs and tool executions MUST be distinguishable.
- FR-044: The system MUST verify tool outcomes before reporting completion.

### Plugins

- FR-050: Plugins MUST declare capabilities and permissions.
- FR-051: Plugin APIs MUST be versioned.
- FR-052: Plugin failure MUST be isolated from critical application services.
- FR-053: Users MUST be able to inspect, disable, and uninstall plugins.

## 5. Non-functional requirements

- NFR-001 Reliability: core live operation must be isolated from non-critical subsystems.
- NFR-002 Performance: startup, idle resource usage, and control latency must be measured on representative hardware.
- NFR-003 Resilience: transient failures must have bounded retries and clear recovery behavior.
- NFR-004 Offline: essential desktop workflows must work without internet access after setup.
- NFR-005 Privacy: data collection and synchronization must be explicit and configurable.
- NFR-006 Security: secrets must be stored using platform-appropriate secure storage.
- NFR-007 Accessibility: core workflows must support keyboard navigation and assistive technologies.
- NFR-008 Portability: user data must use documented, exportable formats.
- NFR-009 Observability: diagnostics must be useful while avoiding unnecessary sensitive data.
- NFR-010 Compatibility: integrations must declare supported versions and capability limits.

## 6. MVP scope

The first useful milestone focuses on a reliable desktop foundation:

- Workspace creation and local persistence.
- Desktop shell and navigation.
- Integration framework and OBS connection.
- Stream and scene state visibility.
- Safe scene-control operations.
- Normalized event ingestion and session timeline.
- Basic chat integration only where API access and policy permit.
- Diagnostics, structured logs, and integration health.
- Minimal plugin contract and permission model.

## 7. Explicitly deferred

Unless evidence changes priorities, defer the following until the foundation is stable:

- A full non-linear video editor.
- A complete avatar renderer or tracking engine.
- A proprietary streaming protocol or video hosting platform.
- A public social network.
- Automatic public posting without confirmation.
- A broad marketplace before plugin security and compatibility are mature.
- Mandatory cloud accounts for local desktop operation.

## 8. Acceptance philosophy

A feature is not complete merely because its happy path works. Acceptance must include failure handling, permission behavior, diagnostics, accessibility considerations, data migration/export implications, and tests for the relevant integration boundary.
