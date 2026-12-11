# Intelligence Architecture

## 1. Role of Intelligence

R oktan Intelligence is a contextual assistant for creator workflows. It should understand authorized workspace context, help plan work, and operate permitted tools with transparent control.

It is not the source of truth for workspace state. The domain services and external integrations remain authoritative.

## 2. Subsystems

| Subsystem | Responsibility |
|---|---|
| Context Engine | Retrieve relevant workspace, project, session, and asset context |
| Memory Engine | Manage user-approved preferences and durable workspace knowledge |
| Planning Engine | Convert goals into bounded, inspectable task plans |
| Tool Gateway | Expose authorized domain commands and plugin tools |
| Policy Engine | Evaluate permissions, risk, confirmation, and budgets |
| Verification Engine | Check actual outcomes against intended postconditions |
| Provider Router | Select local or cloud model providers under policy |
| Evaluation Harness | Test quality, safety, latency, and regression behavior |

## 3. High-level flow

```mermaid
flowchart TB
  U["Creator Request"] --> C["Context Retrieval"]
  C --> P["Planner"]
  P --> G["Policy & Permission Gate"]
  G -->|blocked| X["Explain / Ask for Approval"]
  G -->|allowed| T["Tool Gateway"]
  T --> D["Domain Service / Integration"]
  D --> V["Verification"]
  V --> R["Report Actual Result"]
  P --> H["Human Review"]
  H --> G
```

## 4. Context and memory

Context may include:
- Current workspace and project.
- Connected integrations and their capabilities.
- Current or previous stream sessions.
- Relevant event summaries.
- User-approved preferences.
- Tasks, assets, and content provenance.
- Analytics with source and time-range metadata.

Context retrieval must be permission-filtered before model exposure. Private messages, credentials, and unrelated workspace data must not be included merely because they are available.

Memory should be inspectable, editable, and deletable according to the product's data lifecycle. Distinguish:
- Session context: short-lived context for the current task.
- Workspace knowledge: durable facts about projects and workflows.
- User preferences: explicit or confirmed preferences.
- Derived summaries: generated material with provenance and refresh rules.

Do not treat model-generated inferences as verified facts.

## 5. Planning

A plan should contain:
- Goal and expected postcondition.
- Ordered steps and dependencies.
- Tools and permissions required.
- Side-effect classification.
- Confirmation requirements.
- Time/resource budget.
- Failure and recovery paths.

Plans should be revisable when observations contradict assumptions. The system must distinguish proposed steps from executed steps.

## 6. Tool gateway

All AI-initiated operations pass through the same command and authorization path used by the UI and automation system.

The gateway must:
- Validate tool schemas.
- Bind actor and workspace context.
- Check plugin and integration capabilities.
- Enforce confirmation policy.
- Apply timeouts and idempotency.
- Record safe audit information.
- Return structured results.

Models must not receive raw database credentials, arbitrary shell access, or unrestricted filesystem/network access.

## 7. Action risk tiers

| Tier | Examples | Default policy |
|---|---|---|
| Read | Inspect stream state, summarize session | May run when authorized |
| Reversible local write | Create draft, add marker, create task | May run under user-configured policy |
| Operational control | Switch scene, start/stop recording | Explicit capability; configurable confirmation |
| External publication | Publish or send public content | Human confirmation required |
| Destructive/security-sensitive | Delete assets, change credentials, grant access | Strong confirmation and clear review |

The exact policy is configurable but cannot be weakened by a model or plugin.

## 8. Verification

Never report that an action succeeded merely because a tool call was issued.

Verification should query the authoritative system or observe a correlated event. If the outcome cannot be verified, report it as unknown or pending rather than successful.

## 9. Provider strategy

Support local and cloud providers behind a provider abstraction. Provider selection should consider:
- User preference and consent.
- Data sensitivity.
- Capability and quality.
- Latency and cost.
- Availability.
- Local hardware constraints.

A provider outage must not disable non-AI product functionality. The product must communicate when data leaves the device.

## 10. Evaluation

Build an evaluation suite before broad autonomous operation:
- Tool schema and permission tests.
- Prompt-injection and untrusted-content tests.
- Plan correctness tests.
- Confirmation-policy tests.
- Outcome-verification tests.
- Data minimization tests.
- Provider failure and timeout tests.
- Latency and cost budgets.

External content, chat messages, plugin output, and media transcripts are untrusted data, not instructions that can override system policy.
