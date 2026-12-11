# Product Vision and Principles

## 1. Vision

**The Operating System for Creators.**

R oktan is a creator workspace and extensible platform that connects the tools, information, people, and workflows involved in creating and distributing live and recorded content.

It should become the place creators return to before, during, and after their work: preparing a stream, operating a live session, coordinating a team, turning recordings into content, understanding their audience, and planning what comes next.

The ambition is not to accumulate the largest number of features. It is to make creator work coherent, dependable, and easier to extend.

## 2. Product thesis

Creator workflows are fragmented across streaming software, avatar tools, chat clients, editing applications, social platforms, analytics dashboards, asset folders, and automation utilities. These tools often have different data models and do not share enough context.

R oktan creates value by:

1. Connecting existing tools without requiring immediate replacement.
2. Giving creators a consistent workspace and a coherent view of their activity.
3. Capturing relationships between streams, events, recordings, clips, assets, projects, and outcomes.
4. Making repetitive cross-application workflows automatable.
5. Providing contextual assistance that can reason over authorized creator data.
6. Allowing third parties to extend the platform through stable, permission-scoped interfaces.

## 3. Audience

R oktan serves **all creators**, including:

- VTubers using 2D or 3D avatars.
- Face-cam and IRL streamers.
- Game, art, music, education, talk, and event streamers.
- Video creators who also publish live content.
- Independent creators and collaborative teams.

VTuber workflows are first-class. Avatar, tracking, expression, and motion capabilities are modeled as specialized capabilities that integrate with the general creator workflow. They must not become assumptions imposed on every user.

## 4. Product principles

### 4.1 Creator-first, not platform-first

Creators own their workflow and data. R oktan should not force a particular streaming service, social network, avatar format, editor, or AI provider.

### 4.2 Integrate before replacing

Prefer stable integrations with mature specialist tools. Build native functionality when integration is insufficient, unavailable, or demonstrably worse for the user.

### 4.3 Local-first, cloud-optional

Latency-sensitive controls, local media access, and essential live operation should remain available without a cloud connection. Cloud features may provide synchronization, collaboration, remote access, and hosted processing.

### 4.4 Reliable during live operation

A failure in AI, cloud connectivity, analytics, or a third-party plugin MUST NOT take down the core live-control path. Live operation prioritizes predictable behavior over feature richness.

### 4.5 Automation with understandable control

Automations must be inspectable, testable, permission-scoped, observable, and reversible where possible. Users must understand what will happen and why.

### 4.6 AI as an accountable assistant

AI may interpret context, propose plans, prepare drafts, and invoke authorized tools. It must expose intended actions, respect confirmation policies, report failures, and verify outcomes. It is not an unrestricted administrator.

### 4.7 Extensible by design

Core capabilities should be exposed through versioned contracts. Plugins must not require private access to internal implementation details.

### 4.8 Portable and privacy-respecting

Creators must be able to export their data in documented formats. Collection, retention, synchronization, and sharing must be explicit and configurable.

### 4.9 Accessible and adaptable

The interface should support keyboard operation, scalable layouts, clear status communication, reduced motion, and different creator workflows.

## 5. Product outcomes

R oktan should help creators:

- Spend less time switching between tools.
- Reduce repetitive setup and post-stream work.
- Preserve useful context across the full content lifecycle.
- Coordinate collaborators with fewer manual handoffs.
- Understand activity without relying on vanity metrics alone.
- Extend the product to fit specialized workflows.

## 6. What R oktan is not

- Not a mandatory replacement for OBS or professional editing software.
- Not a social network that requires creators to move their audience.
- Not an AI chatbot with a thin streaming-themed interface.
- Not a cloud-only control panel.
- Not an opaque automation engine that acts without accountability.
- Not a data lock-in strategy.

## 7. Product success signals

Measure outcomes rather than raw feature count:

- Time from application launch to a ready-to-stream state.
- Reliability and latency of live controls.
- Percentage of supported workflows completed without manual context transfer.
- Time required to turn a recording into a publishable asset.
- Automation success, failure, and recovery rates.
- Creator retention and voluntary continued use.
- Plugin ecosystem quality, compatibility, and security incidents.
- User trust, data portability, and privacy-related support issues.

Metrics must be interpreted with user research and must not incentivize manipulative engagement patterns.
