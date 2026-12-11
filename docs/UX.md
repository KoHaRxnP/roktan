# UX and Interaction Design

## 1. Experience goal

R oktan should feel like one coherent creator workspace, not a collection of unrelated dashboards. It should surface the right level of control for the current activity and keep essential live information immediately accessible.

## 2. Information architecture

Proposed desktop navigation:

```text
R oktan
├── Home
├── Live
│   ├── Control Room
│   ├── Chat
│   ├── Events
│   └── Readiness
├── Studio
│   ├── Profiles
│   ├── Scenes & Layouts
│   ├── Avatar & Devices
│   └── Assets
├── Create
│   ├── Recordings
│   ├── Highlights
│   ├── Clips
│   └── Projects
├── Community
├── Insights
├── Flow
├── Intelligence
└── Settings
    ├── Workspace
    ├── Integrations
    ├── Plugins
    ├── Permissions
    └── Preferences
```

Navigation should be adaptable by workspace type and enabled capabilities. Hidden or unavailable integrations should not leave dead-end screens.

## 3. Desktop layout

A candidate desktop shell:

- Global navigation rail.
- Contextual workspace/project header.
- Main work surface.
- Optional inspector or activity panel.
- Persistent status area for runtime and integration health.
- A compact live-control surface that can remain accessible during other tasks.

Do not overload every screen with every metric. Use progressive disclosure and role-appropriate defaults.

## 4. Live control room

Live view should prioritize:
1. Stream state and health.
2. Active scene and safe scene controls.
3. Audio/device status where available.
4. Chat and moderation signals.
5. Event markers and automation status.
6. Connection and recording status.

Critical actions need clear labels, visible current state, and safeguards against accidental activation. Avoid ambiguous icon-only controls for consequential operations.

## 5. Design language

Initial visual direction:
- Dark-first professional workspace, with a complete light theme considered.
- High information density without visual clutter.
- Clear typography hierarchy and consistent spacing.
- Accent colors used for status and focus, not decoration alone.
- Motion used to communicate state transitions; respect reduced-motion settings.
- Consistent components across modules, adapted to platform conventions.

Visual identity is provisional and should be validated with creators rather than treated as a fixed aesthetic specification.

## 6. Interaction principles

- Make current state visible before offering an action.
- Distinguish commands, pending operations, and confirmed outcomes.
- Provide undo or rollback where feasible.
- Preserve user work during navigation and recover from interruptions.
- Make automation and AI actions inspectable.
- Keep keyboard shortcuts discoverable and configurable.
- Provide clear empty, loading, offline, permission-denied, and error states.

## 7. AI interaction

AI should be available in context, not confined to a separate chat destination. A user may ask about the current stream, selected clip, project, or automation.

The interface should distinguish:
- Answer or analysis.
- Suggested plan.
- Awaiting approval.
- Running operation.
- Verified completion.
- Failed or unknown outcome.

Show relevant sources and affected objects. Never use a success animation before the operation is verified.

## 8. Accessibility

- Keyboard navigation for core workflows.
- Screen-reader labels and semantic structure.
- Sufficient contrast and non-color status indicators.
- Text scaling and responsive layouts.
- Reduced-motion support.
- Captions or text alternatives for audio-derived information.
- Avoid relying on precise color perception for monitoring.

## 9. Research and validation

Validate prototypes with different creator types: VTubers, face-cam streamers, video-first creators, and team operators. Observe real workflows and measure task completion, error rates, setup time, and perceived cognitive load.
