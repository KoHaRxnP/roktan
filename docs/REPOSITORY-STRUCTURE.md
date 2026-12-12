# Repository Structure

## 1. Structure goals

Roktan starts as a modular monolith. Process boundaries should be introduced only when isolation, deployment, or resource constraints justify them. The following is a target-oriented proposal, not a claim that every directory exists.

## 2. Proposed layout

~~~text
roktan/
├── apps/                       # Desktop, web, mobile clients
├── crates/
│   ├── roktan-core/             # Shared primitives and identity
│   ├── roktan-domain/           # Workspace and creator domain model
│   ├── roktan-application/      # Commands, queries, orchestration
│   ├── roktan-storage/          # SQLite repositories and migrations
│   ├── roktan-events/           # Event envelope, journal, routing
│   ├── roktan-integration/      # External adapter contracts
│   ├── roktan-runtime/          # Adapter lifecycle and supervision
│   ├── roktan-obs/              # OBS protocol adapter (planned)
│   ├── roktan-automation/       # Workflow runtime (later)
│   ├── roktan-plugin-host/      # Plugin sandbox boundary (later)
│   └── roktan-intelligence/     # Context, planning, policy (later)
├── docs/
├── tests/
└── Cargo.toml
~~~

## 3. Crate responsibilities

| Crate | Owns | Depends on |
|---|---|---|
| roktan-core | IDs and shared primitives | Minimal |
| roktan-domain | Entities and invariants | Core |
| roktan-application | Use cases and orchestration | Domain, core, ports |
| roktan-storage | Persistence and migrations | Domain, application ports |
| roktan-events | Event envelopes and in-process routing | Core |
| roktan-integration | Adapter contracts, capabilities, command/result DTOs | Core |
| roktan-runtime | Adapter registration, lifecycle, capability enforcement | Integration, core |
| roktan-obs | OBS protocol client and event normalization (planned) | Integration, events |

Avoid dependency cycles. Domain types must not depend on Tauri, React, a database driver, or a particular AI provider. External adapter calls pass through runtime capability and lifecycle checks.

## 4. Current implementation

The current implementation includes core, domain, application, storage, events, integration contracts, and synchronous integration runtime supervision. Protocol-specific adapters remain a separate increment.

## 5. Naming

Use lowercase kebab-case for directories. Rust crates use the roktan- prefix. Public package names and plugin IDs should be stable and namespaced.
