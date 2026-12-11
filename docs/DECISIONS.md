# Architecture Decision Records

This file records the current high-level decisions. Significant changes should add a dated or numbered decision entry with context, options, consequences, and migration implications.

## ADR-001: Product identity and scope

- **Status:** Accepted
- **Decision:** The product is named **R oktan** (repository: `roktan`) and targets all creators, including VTubers and face-cam streamers.
- **Context:** A VTuber-only product would exclude adjacent creator workflows and constrain the platform's ecosystem.
- **Consequences:** General creator workflows form the core domain; avatar capabilities are first-class optional capabilities.

## ADR-002: Hybrid platform

- **Status:** Accepted
- **Decision:** Provide Desktop, Web, and Mobile experiences over shared domain contracts.
- **Context:** Live operation needs local device access and low latency, while planning, collaboration, and monitoring benefit from web and mobile access.
- **Consequences:** Desktop is the primary live-operation environment; Web and Mobile have distinct roles. Shared contracts do not require identical UI.

## ADR-003: Platform strategy

- **Status:** Accepted
- **Decision:** Build an extensible creator platform rather than a monolithic replacement for every specialist application.
- **Context:** Existing streaming, avatar, and editing tools already provide valuable capabilities.
- **Consequences:** Integration APIs, event contracts, plugin permissions, and stable SDK boundaries are foundational.

## ADR-004: Local-first essential operation

- **Status:** Accepted
- **Decision:** Essential desktop and live-control workflows must not require cloud or AI availability.
- **Context:** Connectivity and provider availability cannot be assumed during live sessions.
- **Consequences:** Local persistence, local event handling, explicit sync, and failure isolation are required.

## ADR-005: Modular monolith first

- **Status:** Accepted
- **Decision:** Start with a modular monolith and explicit module contracts; split processes or services when justified by isolation, deployment, or performance evidence.
- **Context:** Premature service decomposition increases operational complexity before boundaries are understood.
- **Consequences:** Enforce dependency direction and module ownership from the beginning.

## ADR-006: Candidate implementation stack

- **Status:** Proposed
- **Decision:** Evaluate Rust for core services, Tauri for Desktop, TypeScript/React for UI, SQLite locally, PostgreSQL remotely, and HTTP/WebSocket APIs.
- **Context:** This combination offers native performance, a mature UI ecosystem, and a path from local to hosted capabilities.
- **Consequences:** A technical spike must validate packaging, media/device integration, performance, and maintenance cost before final commitment.

## ADR-007: Event-driven integration

- **Status:** Accepted
- **Decision:** Normalize supported external events into versioned event envelopes and persist important events in a local journal.
- **Context:** Modules need to react to events without tight coupling, and creator activity needs a durable timeline.
- **Consequences:** Event schemas, delivery semantics, idempotency, and retention need explicit contracts.

## ADR-008: AI tool governance

- **Status:** Accepted
- **Decision:** AI tool calls pass through the same authorization, policy, command, and verification boundaries as other operations.
- **Context:** AI assistance must not become an unrestricted privileged execution path.
- **Consequences:** Risk tiers, confirmations, audit records, and postcondition checks are required.

## ADR-009: Plugin isolation

- **Status:** Accepted
- **Decision:** Plugins use declared capabilities and least-privilege grants; sandboxed execution is the preferred direction.
- **Context:** A public ecosystem expands the attack surface and must not compromise live reliability.
- **Consequences:** Plugin SDK, runtime limits, signing, compatibility, and incident response must be designed before a public marketplace.

## ADR-010: MVP focus

- **Status:** Accepted
- **Decision:** The first useful milestone is a local Desktop foundation integrated with OBS, workspace persistence, event history, and safe controls.
- **Context:** A narrow working vertical slice provides evidence and user value sooner than broad unfinished modules.
- **Consequences:** Full editing, advanced AI, mobile, and marketplace capabilities are deferred.
