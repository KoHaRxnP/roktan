# R oktan Documentation

> **R oktan** — The Operating System for Creators.

This directory is the product and engineering design baseline for R oktan: a hybrid, extensible creator platform for VTubers, face-cam streamers, and other live and video creators.

## Start here

1. [Product vision and principles](./VISION.md)
2. [Product requirements](./PRODUCT.md)
3. [System architecture](./ARCHITECTURE.md)
4. [Layers and modules](./LAYERS-AND-MODULES.md)
5. [Platform design](./PLATFORM.md)
6. [Core domain and data model](./DOMAIN-MODEL.md)
7. [Event system and automation](./EVENTS-AND-AUTOMATION.md)
8. [Plugin platform and security](./PLUGINS.md)
9. [Intelligence architecture](./INTELLIGENCE.md)
10. [UX and interaction design](./UX.md)
11. [Repository structure](./REPOSITORY-STRUCTURE.md)
12. [Roadmap and acceptance criteria](./ROADMAP.md)
13. [Architecture decision records](./DECISIONS.md)

## Status and language

These documents describe an **initial proposed design**, not an implementation claim. A technology marked *candidate* is not irrevocably selected. Requirements and architecture must be revised when prototypes, platform constraints, security review, or user research provide better evidence.

The canonical product direction is:

- **Audience:** all creators, with VTuber-specific workflows treated as first-class rather than exclusive.
- **Product shape:** hybrid — desktop, web, and mobile experiences over shared domain concepts and services.
- **Strategy:** an extensible platform that connects workflows and existing tools instead of attempting to replace every specialist application.
- **Operating model:** local-first for latency-sensitive and essential desktop workflows; cloud services are optional enhancements.
- **Extensibility:** documented APIs, permission-scoped plugins, and a creator/developer ecosystem.

## Document conventions

- **MUST / MUST NOT** indicate normative requirements.
- **SHOULD / SHOULD NOT** indicate strong recommendations that may be overridden with documented rationale.
- **MAY** indicates an optional capability.
- “MVP” means the first useful, reliable product slice, not a promise that every module is production-complete.
- Architecture diagrams use Mermaid and are intended to remain close to the text specifications.

## Scope boundary

R oktan is not defined as a replacement for OBS, every avatar application, every editor, or every social platform. It is the coordination, context, automation, and workflow layer that makes those tools work together coherently. Native capabilities may be added when they provide a clear user benefit and can meet reliability expectations.
