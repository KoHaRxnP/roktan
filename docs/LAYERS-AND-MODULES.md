# Layers and Modules

## 1. Layer responsibilities

| Layer | Responsibility | Must not own |
|---|---|---|
| Experience | Desktop, web, mobile presentation and interaction | Domain truth, external protocol state |
| Workspace | Creator-facing organization of projects, channels, assets, members | Low-level transport details |
| Intelligence | Context, memory, planning, tool selection, verification | Unmediated privileged access |
| Automation | Event routing, workflow definitions, scheduling, execution | Plugin secrets or UI state |
| Integration | Adapters for external tools, platforms, devices | Canonical creator domain model |
| Core | Domain rules, persistence, identity, authorization, contracts | Product-specific presentation |

Cross-layer calls should use explicit interfaces. Avoid arbitrary imports from one module's internal implementation into another.

## 2. Product modules

### 2.1 Lumina Live equivalent — Live Operations

Responsibilities:
- Stream session lifecycle and status.
- Scene and source controls through adapters.
- Audio and device status where supported.
- Chat aggregation and moderation signals.
- Live event timeline.
- Readiness diagnostics.

Non-goals for the initial milestone:
- Replacing the complete OBS rendering and compositing engine.
- Owning platform-specific streaming transport.
- Guaranteeing capabilities not exposed by external APIs.

### 2.2 Studio

Responsibilities:
- Stream profiles and scene references.
- Avatar and camera integration configuration.
- Layout, overlay, and media asset organization.
- Reusable production presets.
- Device and integration readiness.

Avatar capabilities should be modeled as adapters/capabilities: tracking input, expression parameters, motion triggers, avatar metadata, and output control. A creator without an avatar must not see avatar setup as a required workflow.

### 2.3 Intelligence

Responsibilities:
- Contextual question answering over authorized workspace data.
- Suggestions and task planning.
- Tool invocation through a controlled gateway.
- Summaries and analysis with source references.
- Verification and action reporting.

### 2.4 Create

Responsibilities:
- Recording and clip catalog.
- Highlight review and clip-range suggestions.
- Metadata and thumbnail workflows.
- Export and handoff to specialist editing tools.
- Content provenance and derived-asset relationships.

Native editing is a later decision, not an MVP assumption.

### 2.5 Community

Responsibilities:
- Unified view of supported community interactions.
- Moderation queues and delegated review.
- Events, announcements, and community activity records.
- Workspace member and collaborator workflows.

R oktan should not claim ownership of platform audience identities or private data that the external service does not expose.

### 2.6 Flow

Responsibilities:
- Event triggers.
- Conditions and filters.
- Actions and action parameters.
- Scheduling and rate limits.
- Dry runs, execution logs, retries, and pause controls.

### 2.7 Insights

Responsibilities:
- Data ingestion and metric definitions.
- Session and content performance views.
- Trend and comparison analysis.
- Data quality and attribution warnings.
- Exportable reports.

Metrics must preserve their source, time range, definition, and known limitations.

## 3. Core platform services

Core services shared by modules:

- Workspace and membership service.
- Identity and authorization service.
- Domain event journal.
- Command dispatcher.
- Integration registry and lifecycle manager.
- Asset metadata and content provenance service.
- Configuration and secret references.
- Sync engine.
- Notification service.
- Diagnostics and audit service.
- Plugin host and compatibility registry.

## 4. Module interaction rules

1. Modules communicate through published contracts, commands, queries, and events.
2. Modules MUST NOT write directly to another module's tables.
3. A module owns its domain invariants and migrations.
4. Cross-module workflows use orchestration or events, not hidden call chains.
5. Shared contracts are versioned and compatibility-tested.
6. UI modules may compose multiple domain services but cannot bypass authorization.
7. A module can be disabled when doing so does not violate core data integrity.

## 5. Capability-based integrations

Do not assume every adapter implements every operation. Each integration advertises capabilities such as:

- `stream.status.read`
- `stream.lifecycle.control`
- `scene.list.read`
- `scene.active.read`
- `scene.switch`
- `chat.messages.read`
- `avatar.expression.write`
- `recording.metadata.read`

The UI and automation editor should derive available actions from declared capabilities and permissions, not from hard-coded assumptions.
