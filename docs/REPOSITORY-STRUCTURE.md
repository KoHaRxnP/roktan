# Repository Structure

## 1. Structure goals

The repository should reflect architectural boundaries and make ownership explicit. Avoid premature microservices or a large number of empty crates. Start with a modular monolith and split runtime processes only where isolation, deployment, or resource constraints justify it.

The following is a **target-oriented proposal**, not a claim that these directories already exist.

## 2. Proposed top-level layout

```text
roktan/
├── apps/
│   ├── desktop/                 # Desktop shell and composition root
│   ├── web/                     # Web workspace application
│   └── mobile/                  # Mobile companion (later phase)
├── crates/
│   ├── roktan-core/             # Core domain contracts and shared primitives
│   ├── roktan-application/      # Commands, queries, orchestration
│   ├── roktan-domain/           # Workspace and creator domain model
│   ├── roktan-storage/          # SQLite repositories and migrations
│   ├── roktan-events/           # Event envelope, journal, routing contracts
│   ├── roktan-automation/       # Workflow model and execution runtime
│   ├── roktan-integrations/     # Integration host and adapter interfaces
│   ├── roktan-plugin-host/      # Plugin lifecycle and sandbox boundary
│   ├── roktan-intelligence/     # Context, planning, policy, verification
│   ├── roktan-media/            # Media metadata and worker coordination
│   └── roktan-api/              # API types and transport boundary
├── packages/
│   ├── ui/                      # Shared design system
│   ├── contracts/               # TypeScript schemas and generated clients
│   ├── sdk/                     # Plugin SDK
│   └── config/                  # Shared lint/build configuration
├── plugins/
│   └── examples/                # Example and development plugins
├── services/
│   ├── sync/                    # Optional synchronization service (later)
│   ├── api/                     # Optional hosted API (later)
│   └── catalog/                 # Plugin catalog (later)
├── docs/
│   ├── README.md
│   ├── VISION.md
│   ├── PRODUCT.md
│   ├── ARCHITECTURE.md
│   ├── LAYERS-AND-MODULES.md
│   ├── PLATFORM.md
│   ├── DOMAIN-MODEL.md
│   ├── EVENTS-AND-AUTOMATION.md
│   ├── PLUGINS.md
│   ├── INTELLIGENCE.md
│   ├── UX.md
│   ├── REPOSITORY-STRUCTURE.md
│   ├── ROADMAP.md
│   └── DECISIONS.md
├── tests/
│   ├── contract/
│   ├── integration/
│   ├── fixtures/
│   └── performance/
├── tools/
├── Cargo.toml
├── package.json
└── README.md
```

## 3. Rust crate responsibilities

| Crate | Owns | Depends on |
|---|---|---|
| roktan-domain | Entities, invariants, domain events | Minimal shared primitives |
| roktan-core | IDs, errors, clocks, shared contracts | Minimal |
| roktan-application | Use cases and orchestration | Domain, ports |
| roktan-storage | Persistence implementations and migrations | Domain, application ports |
| roktan-events | Event schemas, journal abstractions, routing | Core |
| roktan-automation | Workflow definitions and runtime | Events, application ports |
| roktan-integrations | Adapter interfaces and lifecycle | Core, events |
| roktan-plugin-host | Manifest, permissions, sandbox host | Core, integration contracts |
| roktan-intelligence | Context, planner, policy, verification | Application ports |
| roktan-media | Media task coordination and metadata | Core, application ports |
| roktan-api | Transport DTOs and API handlers | Application |

Avoid dependency cycles. Domain types should not depend on Tauri, React, a database driver, or a particular AI provider.

## 4. Dependency direction

```mermaid
flowchart BT
  DOMAIN["Domain"]
  CORE["Core Contracts"]
  APP["Application"]
  ADAPTERS["Storage / Integrations / Media"]
  HOST["Desktop Host / API"]
  UI["Desktop / Web / Mobile UI"]
  DOMAIN --> APP
  CORE --> APP
  APP --> ADAPTERS
  APP --> HOST
  HOST --> UI
```

The diagram is conceptual: dependencies should be expressed through ports/interfaces so the application layer does not depend on concrete adapters.

## 5. Initial implementation advice

Do not create every proposed crate immediately. Begin with the smallest set that preserves useful boundaries:

- domain/core
- application
- storage
- events
- integrations
- desktop host

Extract automation, plugin host, intelligence, and media workers when their contracts and responsibilities are concrete enough to test independently.

## 6. Naming

Use lowercase kebab-case for directory names. Rust crates use the `roktan-` prefix. Public package names and plugin IDs should be stable and namespaced. Avoid embedding release numbers in source directory names.
