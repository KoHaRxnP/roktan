# Platform Design

## 1. Platform model

R oktan is hybrid: Desktop, Web, and Mobile are distinct experiences over shared domain contracts and, where appropriate, shared services.

```mermaid
flowchart TB
  subgraph Clients
    DESK["Desktop — live operations"]
    WEB["Web — workspace management"]
    MOB["Mobile — companion and remote control"]
  end
  subgraph Shared["Shared Platform Contracts"]
    API["Versioned API"]
    AUTH["Identity / Authorization"]
    DOMAIN["Domain Commands & Queries"]
    SYNC["Sync Protocol"]
  end
  subgraph Runtime["Runtime Services"]
    LOCAL["Local Core Runtime"]
    CLOUD["Optional Cloud Services"]
    INT["Integration Workers"]
  end
  DESK <--> LOCAL
  DESK <--> API
  WEB <--> API
  MOB <--> API
  API <--> CLOUD
  LOCAL <--> SYNC
  CLOUD <--> SYNC
  LOCAL <--> INT
```

## 2. Desktop

Desktop is the primary environment for live operation because it has direct access to local devices, media files, streaming software, and low-latency controls.

Desktop responsibilities:
- Local workspace and asset access.
- Integration lifecycle and local device discovery.
- Live status and controls.
- Local event journal.
- Automation execution for local actions.
- Recording and media task coordination.
- Optional local AI inference.

Desktop requirements:
- Essential controls remain available offline.
- Startup and background resource use are measured.
- Long-running tasks are supervised and cancellable.
- UI updates do not block the live-control service.
- OS permissions and secure secret storage are used appropriately.

## 3. Web

Web is optimized for workflows that benefit from broad access and collaboration:

- Workspace and team administration.
- Project and content planning.
- Analytics and reports.
- Automation design and review.
- Asset metadata management.
- Plugin discovery and administration.
- Account and synchronization settings.

Web MUST NOT pretend to have access to desktop-local devices or files unless a paired desktop agent explicitly exposes a permitted operation.

## 4. Mobile

Mobile is a companion, not a reduced desktop clone:

- Stream status and alerts.
- Chat and moderation views where supported.
- Approved remote actions.
- Quick notes and markers.
- Schedule and task review.
- Basic analytics.
- Secure pairing and session revocation.

Background execution, notification delivery, local network access, and OS restrictions must be treated as platform constraints, not assumed capabilities.

## 5. Shared contracts

Clients share:
- Domain identifiers and schemas.
- API versioning rules.
- Authorization semantics.
- Event names and payload schemas.
- Error categories.
- Pagination and synchronization behavior.
- User-visible operation states.

UI components may differ by platform. Shared domain logic should not depend on a particular UI framework.

## 6. Local-first synchronization

Local-first means:
- Local writes are committed before optional remote synchronization.
- Sync state is visible.
- Conflicts are resolved by domain-specific rules, not a universal last-write-wins policy.
- Large media uploads are opt-in or governed by explicit workspace policy.
- Offline changes are queued with stable operation identifiers.
- Deleting or revoking access has defined propagation semantics.

Do not sync secrets or raw media by default. Store references and metadata where possible.

## 7. Pairing and remote control

A mobile device pairing with Desktop should use short-lived pairing credentials, explicit device approval, revocable sessions, and narrowly scoped permissions.

Remote control MUST:
- Be disabled until explicitly enabled.
- Show the paired device and active session.
- Require authorization per action category.
- Avoid exposing arbitrary shell or filesystem access.
- Provide a fast revoke path.

## 8. Packaging and updates

Desktop updates must be signed and integrity-checked. Updates should support rollback or recovery from interrupted installation where feasible.

Web deployment should support staged rollout and API compatibility. Mobile releases must respect store review and platform permission requirements.

## 9. Platform release sequence

1. Desktop local runtime and core workflows.
2. Web read-oriented workspace and analytics views.
3. Web collaboration and administration.
4. Mobile companion and secure pairing.
5. Deeper cross-device workflows and offline synchronization.
