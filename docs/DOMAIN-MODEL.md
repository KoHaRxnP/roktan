# Core Domain and Data Model

## 1. Modeling principles

The domain model represents creator work, not the internal structure of a particular streaming platform.

- Use stable internal identifiers.
- Preserve external identifiers separately with their provider namespace.
- Keep timestamps in UTC and retain source timestamps when useful.
- Represent provenance between source and derived content.
- Separate metadata from large binary media.
- Model permissions at workspace and resource boundaries.
- Avoid assuming every creator has a channel, avatar, team, or cloud account.

## 2. Core entities

| Entity | Purpose | Important relationships |
|---|---|---|
| User | Authenticated person | Workspace memberships, devices |
| Workspace | Creator's organizational boundary | Members, projects, integrations |
| Membership | User role and workspace access | User, workspace |
| Project | Work unit or production | Sessions, assets, tasks |
| Channel | External publishing identity reference | Workspace, provider |
| Integration | Configured external connection | Workspace, capabilities |
| Device | Paired client or local runtime | User, workspace |
| StreamSession | A live session | Project, channel, events, recordings |
| Event | Immutable occurrence record | Session, source, correlation |
| Asset | Media or document metadata | Project, session, provenance |
| Recording | Captured media reference | Session, asset |
| Clip | Selected media range or derived file | Recording, source events |
| Automation | Trigger-condition-action definition | Workspace, executions |
| AutomationExecution | One workflow run | Automation, events, action results |
| Task | Human or AI-assisted work item | Project, assets, owner |
| Insight | Computed observation with source data | Session, content, metric definition |
| PluginInstallation | Installed extension and grants | Workspace, plugin package |

## 3. Relationship diagram

```mermaid
erDiagram
  USER ||--o{ MEMBERSHIP : joins
  WORKSPACE ||--o{ MEMBERSHIP : contains
  WORKSPACE ||--o{ PROJECT : owns
  WORKSPACE ||--o{ INTEGRATION : configures
  WORKSPACE ||--o{ CHANNEL : references
  PROJECT ||--o{ STREAM_SESSION : organizes
  CHANNEL ||--o{ STREAM_SESSION : publishes
  STREAM_SESSION ||--o{ EVENT : records
  STREAM_SESSION ||--o{ RECORDING : captures
  RECORDING ||--o{ CLIP : produces
  PROJECT ||--o{ ASSET : uses
  ASSET ||--o{ ASSET : derives
  WORKSPACE ||--o{ AUTOMATION : defines
  AUTOMATION ||--o{ AUTOMATION_EXECUTION : runs
  EVENT ||--o{ AUTOMATION_EXECUTION : triggers
  PROJECT ||--o{ TASK : tracks
  WORKSPACE ||--o{ PLUGIN_INSTALLATION : installs
```

## 4. Example conceptual schemas

These are illustrative domain shapes, not final serialized API schemas.

```ts
type Id = string; // opaque, globally unique identifier

interface Workspace {
  id: Id;
  name: string;
  createdAt: string;
  updatedAt: string;
}

interface Project {
  id: Id;
  workspaceId: Id;
  name: string;
  kind: "stream" | "video" | "event" | "general";
  status: "active" | "archived";
}

interface StreamSession {
  id: Id;
  workspaceId: Id;
  projectId?: Id;
  channelId?: Id;
  providerSessionId?: string;
  status: "preparing" | "live" | "ended" | "unknown";
  startedAt?: string;
  endedAt?: string;
}

interface Asset {
  id: Id;
  workspaceId: Id;
  projectId?: Id;
  kind: "image" | "audio" | "video" | "document" | "other";
  contentHash?: string;
  storageRef: string;
  metadata: Record<string, unknown>;
}

interface ProvenanceEdge {
  sourceAssetId: Id;
  derivedAssetId: Id;
  relation: "clip_of" | "thumbnail_for" | "transcode_of" | "edited_from";
  createdAt: string;
}
```

## 5. Persistence

### Local store

SQLite is the initial candidate for:
- Workspace and project metadata.
- Integration configuration references.
- Event journal index and checkpoints.
- Automation definitions and execution state.
- Asset metadata and local storage references.
- Migration history.

Media binaries should normally remain files or managed blobs with content hashes, not rows in the primary relational database.

### Remote store

PostgreSQL is the candidate for synchronized metadata, team collaboration, and account-level services. Remote persistence must not be required for local live operations.

### Migrations

- Every schema change must have an ordered migration.
- Migrations must be tested against both empty and representative existing databases.
- Destructive migrations require explicit data-preservation analysis.
- Export formats must be versioned independently of internal database schemas.

## 6. Data ownership and deletion

Workspace data belongs to the workspace owner subject to team agreements and applicable service terms. The product must define:
- Export scope and format.
- Local deletion behavior.
- Remote deletion and synchronization.
- Member removal and ownership transfer.
- Retention of audit records.
- Third-party provider data limitations.

## 7. Data classification

Suggested initial classes:

- Public: intentionally published metadata.
- Workspace: ordinary project and workflow data.
- Private: drafts, private notes, unpublished media metadata.
- Secret: tokens, credentials, pairing secrets.
- Sensitive content: private messages or other content requiring additional handling.

Secrets must never be stored in ordinary application logs or plugin-readable configuration. Access to private content must be permission-checked and minimized.
