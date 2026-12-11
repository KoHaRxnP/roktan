# Repository Structure

## 1. Structure goals

The repository reflects architectural boundaries while avoiding premature microservices. Start with a modular monolith and split runtime processes only where isolation, deployment, or resource constraints justify it.

The following is a target-oriented proposal, not a claim that every directory exists.

## 2. Proposed top-level layout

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
│   ├── roktan-runtime/          # Lifecycle supervision (planned)
│   ├── roktan-obs/              # OBS protocol adapter (planned)
│   ├── roktan-automation/       # Workflow runtime (later)
│   ├── roktan-plugin-host/      # Plugin sandbox boundary (later)
│   ├── roktan-intelligence/     # Context, planning, policy (later)
│   └── roktan-media/            # Media workers (later)
├── docs/
├── tests/
└── Cargo.toml
~~~

## 3. Rust crate responsibilities

| Crate | Owns | Depends on |
|---|---|---|
| roktan-core | IDs and shared primitives | Minimal |
| roktan-domain | Entities and invariants | Core |
| roktan-application | Use cases and orchestration | Domain, core, ports |
| roktan-storage | Persistence and migrations | Domain, application ports |
| roktan-events | Event envelopes and in-process routing | Core |
| roktan-integration | Adapter contracts, capabilities, command/result DTOs | Core |
| roktan-runtime | Adapter lifecycle, supervision, health and retry policy (planned) | Integration, events |
| roktan-obs | OBS protocol client and event normalization (planned) | Integration, events |
| roktan-automation | Workflow definitions and runtime | Events, application ports |
| roktan-plugin-host | Manifest, permissions, sandbox host | Core, integration contracts |

Avoid dependency cycles. Domain types must not depend on Tauri, React, a database driver, or a particular AI provider.

## 4. Dependency direction

Dependencies should be expressed through ports/interfaces so the application layer does not depend on concrete adapters. External adapters implement integration contracts and report events through the core event ingress.

## 5. Initial implementation advice

The current implementation includes core, domain, application, storage, events, and integration contracts. Runtime supervision and protocol-specific adapters remain separate increments.

## 6. Naming

Use lowercase kebab-case for directories. Rust crates use the roktan- prefix. Public package names and plugin IDs should be stable and namespaced.
