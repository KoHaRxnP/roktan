# Plugin Platform and Security

## 1. Goals

The plugin platform allows third-party developers and creators to add integrations, actions, triggers, panels, analysis providers, and workflow templates without depending on private core internals.

Security and compatibility are foundational requirements, not marketplace features to add later.

## 2. Plugin capability categories

- Integration adapters: connect external applications and services.
- Event sources: publish normalized events.
- Automation actions: perform declared operations.
- Automation triggers: expose event or schedule conditions.
- UI extensions: provide bounded panels or views.
- Intelligence tools: expose narrowly scoped operations to the tool gateway.
- Data exporters/importers: move user-owned data through documented formats.

## 3. Manifest concept

Illustrative manifest:

```yaml
id: example.obs-helper
name: OBS Helper
version: 0.1.0
apiVersion: "1"
entrypoint: plugin
capabilities:
  - integration.obs.read
  - integration.obs.scene.switch
permissions:
  - workspace.read
  - stream.status.read
  - scene.list.read
  - scene.switch
runtime:
  kind: wasm
```

The actual manifest schema must be machine-validated and versioned. Display metadata is not a permission grant.

## 4. Permission model

Use least privilege:
- Declare requested permissions before installation.
- Explain permissions in user-facing language.
- Grant per workspace where practical.
- Separate read and write capabilities.
- Separate local device access from remote service access.
- Require additional confirmation for consequential operations.
- Allow revocation without uninstalling the entire application.

A plugin MUST NOT inherit the permissions of the user who installed it. Every operation is checked against the current actor, workspace, plugin grant, and resource policy.

## 5. Runtime isolation

Preferred initial direction: sandboxed WebAssembly for portable logic, with host-mediated capabilities. Native extensions may be considered for trusted, performance-sensitive integrations only after a separate threat model and signing policy.

The host should enforce:
- Filesystem allowlists.
- Network egress policy.
- CPU, memory, and execution-time budgets.
- Capability-scoped host calls.
- Secret isolation.
- Process or instance termination.
- Version compatibility checks.

A plugin UI should not gain arbitrary access to application internals or privileged host APIs.

## 6. Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Discovered
  Discovered --> Validating
  Validating --> Installed: valid + user approval
  Validating --> Rejected: invalid / unsafe
  Installed --> Enabled
  Enabled --> Disabled: user / policy / failure
  Disabled --> Enabled: user re-enables
  Enabled --> Updating
  Updating --> Enabled: compatible update
  Updating --> Disabled: failed update
  Installed --> Uninstalled
  Disabled --> Uninstalled
```

Installation, enablement, permission grants, updates, and uninstallation are distinct states.

## 7. Compatibility and versioning

- Plugin API versions are independent from application release versions.
- APIs follow explicit compatibility policy.
- Breaking changes require a new API major version or a documented migration path.
- Plugins declare supported host versions and capabilities.
- The host must be able to disable incompatible plugins safely.
- Contract tests and sample plugins should be part of the SDK.

## 8. Distribution and marketplace

A future catalog may provide discovery, documentation, reviews, signatures, compatibility metadata, and update delivery.

A marketplace listing is not a security guarantee. The host must still enforce runtime policy. Publisher identity, package integrity, update provenance, and incident response need explicit design before public distribution.

## 9. Security requirements

- No arbitrary secret access.
- No implicit filesystem access.
- No unrestricted network access by default.
- No direct database access.
- No unbounded background tasks.
- No ability to disable core safety controls.
- All privileged operations pass through host authorization.
- Plugin crashes and resource exhaustion are isolated.
- Users can inspect permissions and revoke access.

## 10. Developer experience

Provide:
- SDK and API reference.
- Plugin templates.
- Local development mode.
- Capability simulator and test fixtures.
- Structured logs.
- Compatibility checker.
- Example integrations.
- Publishing and signing guidance.

The SDK should encourage stable contracts rather than exposing internal Rust types as permanent public API.
