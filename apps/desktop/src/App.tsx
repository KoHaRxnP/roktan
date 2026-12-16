import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";

type RuntimeStatus = "checking" | "connected" | "disconnected";

type Scene = { name: string; uuid?: string | null };
type RecentEvent = {
  sequence: number;
  eventType: string;
  source: string;
  occurredAtUnixMs: number;
  payload: unknown;
};
type AutomationRun = {
  id: string;
  ruleName: string;
  eventType: string;
  status: "running" | "succeeded" | "failed" | "interrupted";
  startedAtUnixMs: number;
  finishedAtUnixMs: number | null;
  error: string | null;
};
type AutomationAttempt = {
  id: string;
  runId: string;
  attemptNumber: number;
  status: "running" | "succeeded" | "failed" | "interrupted";
  startedAtUnixMs: number;
  finishedAtUnixMs: number | null;
  error: string | null;
  failureCode: string | null;
  retryable: boolean | null;
};
type AutomationRule = {
  id: string;
  name: string;
  eventType: string;
  action: { type: "switch_obs_scene"; scene_name: string };
  enabled: boolean;
};

function formatDuration(startedAtUnixMs: number, finishedAtUnixMs: number | null): string {
  const elapsed = Math.max(0, (finishedAtUnixMs ?? Date.now()) - startedAtUnixMs);
  if (elapsed < 1000) return `${elapsed} ms`;
  const seconds = Math.floor(elapsed / 1000);
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  const remainingSeconds = seconds % 60;
  if (minutes < 60) return remainingSeconds === 0 ? `${minutes}m` : `${minutes}m ${remainingSeconds}s`;
  const hours = Math.floor(minutes / 60);
  const remainingMinutes = minutes % 60;
  return remainingMinutes === 0 ? `${hours}h` : `${hours}h ${remainingMinutes}m`;
}

function isDesktop(): boolean {
  return isTauri();
}

export default function App() {
  const [runtimeStatus, setRuntimeStatus] = useState<RuntimeStatus>("checking");
  const [scenes, setScenes] = useState<Scene[]>([]);
  const [activeScene, setActiveScene] = useState("");
  const [recentEvents, setRecentEvents] = useState<RecentEvent[]>([]);
  const [automationRules, setAutomationRules] = useState<AutomationRule[]>([]);
  const [automationRuns, setAutomationRuns] = useState<AutomationRun[]>([]);
  const [automationAttempts, setAutomationAttempts] = useState<Record<string, AutomationAttempt[]>>({});
  const [expandedRunId, setExpandedRunId] = useState<string | null>(null);
  const [ruleName, setRuleName] = useState("");
  const [triggerEvent, setTriggerEvent] = useState("obs.stream.state_changed");
  const [targetScene, setTargetScene] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    if (!isDesktop()) {
      setRuntimeStatus("disconnected");
      return;
    }

    invoke<{ connected: boolean }>("get_obs_status")
      .then((status) => setRuntimeStatus(status.connected ? "connected" : "disconnected"))
      .catch((reason: unknown) => {
        setRuntimeStatus("disconnected");
        setError(reason instanceof Error ? reason.message : String(reason));
      });
    void refreshAutomations();
    void refreshAutomationRuns();
  }, []);

  async function refreshEvents() {
    if (!isDesktop()) return;
    try {
      const events = await invoke<RecentEvent[]>("list_recent_events");
      setRecentEvents(events);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function refreshAutomations() {
    if (!isDesktop()) return;
    try {
      const rules = await invoke<AutomationRule[]>("list_automation_rules");
      setAutomationRules(rules);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function refreshAutomationRuns() {
    if (!isDesktop()) return;
    try {
      const runs = await invoke<AutomationRun[]>("list_automation_runs");
      setAutomationRuns(runs);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function toggleAttempts(runId: string) {
    if (!isDesktop()) return;
    if (expandedRunId === runId) {
      setExpandedRunId(null);
      return;
    }
    setExpandedRunId(runId);
    setError("");
    try {
      const attempts = await invoke<AutomationAttempt[]>("list_automation_attempts", { runId });
      setAutomationAttempts((current) => ({ ...current, [runId]: attempts }));
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function retryAutomation(runId: string) {
    if (!isDesktop()) return;
    setError("");
    try {
      await invoke("retry_automation_run", { runId });
      await refreshAutomationRuns();
      const attempts = await invoke<AutomationAttempt[]>("list_automation_attempts", { runId });
      setAutomationAttempts((current) => ({ ...current, [runId]: attempts }));
      setExpandedRunId(runId);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function createAutomation() {
    if (!isDesktop() || !ruleName.trim() || !targetScene.trim()) return;
    setError("");
    try {
      await invoke("create_automation_rule", {
        name: ruleName,
        eventType: triggerEvent,
        action: { type: "switch_obs_scene", scene_name: targetScene },
      });
      setRuleName("");
      await refreshAutomations();
      await refreshAutomationRuns();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function toggleAutomation(rule: AutomationRule) {
    if (!isDesktop()) return;
    setError("");
    try {
      await invoke("set_automation_enabled", { ruleId: rule.id, enabled: !rule.enabled });
      await refreshAutomations();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function refreshScenes() {
    if (!isDesktop()) return;
    setError("");
    try {
      const result = await invoke<{ scenes: Scene[]; currentProgramSceneName: string | null }>("list_obs_scenes");
      setScenes(result.scenes);
      setActiveScene(result.currentProgramSceneName ?? "");
      setRuntimeStatus("connected");
      await refreshEvents();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  useEffect(() => {
    if (!isDesktop() || !connected) return;
    void refreshEvents();
    const timer = window.setInterval(() => void refreshEvents(), 5000);
    return () => window.clearInterval(timer);
  }, [runtimeStatus]);

  async function selectScene(sceneName: string) {
    if (!isDesktop()) return;
    setError("");
    try {
      await invoke("switch_obs_scene", { sceneName });
      setActiveScene(sceneName);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  const connected = runtimeStatus === "connected";

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand"><span className="brand-mark">R</span><span>roktan</span></div>
        <div className="workspace-switcher"><span className="workspace-dot" /> Personal workspace <span className="chevron">⌄</span></div>
        <nav aria-label="Main navigation">
          <p className="nav-label">WORKSPACE</p>
          <a className="nav-item selected" href="#overview"><span>◫</span> Overview</a>
          <a className="nav-item" href="#live"><span>◉</span> Live control</a>
          <a className="nav-item" href="#events"><span>≋</span> Event timeline</a>
          <a className="nav-item" href="#automations"><span>⌘</span> Automations</a>
          <p className="nav-label integrations-label">CONNECTIONS</p>
          <a className="nav-item" href="#obs"><span className="obs-icon">◉</span> OBS Studio</a>
          <a className="nav-item" href="#plugins"><span>＋</span> Integrations</a>
        </nav>
        <div className="sidebar-bottom"><div className="avatar">K</div><div><strong>Local profile</strong><small>Personal workspace</small></div><span className="more">···</span></div>
      </aside>

      <main className="main">
        <header className="topbar"><div><span className="breadcrumb">Workspace</span><span className="slash">/</span><strong>Overview</strong></div><div className="topbar-right"><span className="local-badge"><i /> LOCAL MODE</span><button className="icon-button" aria-label="Settings">⚙</button></div></header>
        <section className="content">
          <div className="page-heading"><div><p className="eyebrow">CREATOR WORKSPACE</p><h1>Good evening.</h1><p className="subtitle">Your production workspace, in one place.</p></div><div className="date-chip">SATURDAY, DEC 12</div></div>

          <section className="status-card" aria-label="OBS connection status">
            <div className="status-main"><div className="integration-logo">◉</div><div><p className="card-kicker">INTEGRATION STATUS</p><h2>OBS Studio</h2><p className="muted">Local WebSocket connection</p></div></div>
            <div className="connection-state"><span className={connected ? "status-dot online" : "status-dot"} />{runtimeStatus === "checking" ? "Checking…" : connected ? "Connected" : "Not connected"}</div>
            <div className="status-actions"><button className="button-secondary" onClick={connected ? () => invoke("disconnect_obs").then(() => setRuntimeStatus("disconnected")).catch((reason: unknown) => setError(String(reason))) : () => invoke("connect_obs").then(() => setRuntimeStatus("connected")).catch((reason: unknown) => setError(String(reason)))} disabled={runtimeStatus === "checking"}>{connected ? "Disconnect" : "Connect OBS"}</button><button className="button-secondary" onClick={refreshScenes} disabled={!connected}>Refresh scenes</button><span className="protocol-label">WEBSOCKET v5</span></div>
          </section>

          <div className="section-title"><div><h2>Live workspace</h2><p>Operate your connected tools without replacing them.</p></div><span className="section-tag">LOCAL-FIRST</span></div>
          <div className="dashboard-grid">
            <section className="panel scene-panel" id="live">
              <div className="panel-header"><div><h3>Scene control</h3><p>Switch the active OBS program scene.</p></div><span className="panel-icon">▧</span></div>
              {scenes.length > 0 ? <div className="scene-list">{scenes.map((scene) => <button key={scene.name} className={activeScene === scene.name ? "scene-row active" : "scene-row"} onClick={() => selectScene(scene.name)}><span className="scene-thumb">▧</span><span>{scene.name}</span></button>)}</div> : <div className="empty-state"><span className="empty-icon">▧</span><strong>No scene data yet</strong><p>Connect OBS and refresh to load your scenes.</p></div>}
            </section>
            <section className="panel activity-panel" id="events">
              <div className="panel-header"><div><h3>Recent activity</h3><p>Events recorded by your workspace.</p></div><span className="panel-icon">≋</span></div>
              {recentEvents.length > 0 ? <div className="event-list">{recentEvents.map((event) => <article className="event-row" key={event.sequence}><span className="event-marker" /><div className="event-copy"><strong>{event.eventType.replaceAll(".", " ")}</strong><small>{event.source} · {new Date(event.occurredAtUnixMs).toLocaleTimeString()}</small></div><span className="event-sequence">#{event.sequence}</span></article>)}</div> : <div className="empty-state"><span className="empty-icon">◷</span><strong>Nothing here yet</strong><p>Integration events will appear here as they arrive.</p></div>}
            </section>
          </div>

          <section className="panel automation-panel" id="automations">
            <div className="panel-header">
              <div><h3>Automation rules</h3><p>Configure event triggers and OBS scene actions.</p></div>
              <span className="panel-icon">⌘</span>
            </div>
            <div className="automation-notice">
              When OBS is connected, matching stream-state events execute the configured scene switch.
            </div>
            <div className="automation-form">
              <label>Rule name<input value={ruleName} onChange={(event) => setRuleName(event.target.value)} placeholder="Go live scene" maxLength={100} /></label>
              <label>When<select value={triggerEvent} onChange={(event) => setTriggerEvent(event.target.value)}>
                <option value="obs.stream.state_changed">OBS stream state changes</option>
              </select></label>
              <label>Switch OBS scene to<input value={targetScene} onChange={(event) => setTargetScene(event.target.value)} placeholder="Live" maxLength={100} /></label>
              <button className="button-secondary" onClick={createAutomation} disabled={!isDesktop() || !ruleName.trim() || !targetScene.trim()}>Create rule</button>
            </div>
            {automationRules.length > 0 ? <div className="automation-list">
              {automationRules.map((rule) => <article className="automation-row" key={rule.id}>
                <div className="automation-copy"><strong>{rule.name}</strong><small>{rule.eventType.replaceAll(".", " ")} → {rule.action.scene_name}</small></div>
                <span className={rule.enabled ? "connection-pill ready" : "connection-pill"}>{rule.enabled ? "ENABLED" : "DISABLED"}</span>
                <button className="text-button" onClick={() => toggleAutomation(rule)}>{rule.enabled ? "Disable" : "Enable"}</button>
              </article>)}
            </div> : <p className="automation-empty">No automation rules have been created.</p>}
          </section>

          <section className="panel automation-panel" id="automation-history">
            <div className="panel-header"><div><h3>Execution history</h3><p>Durable outcomes of triggered automation rules.</p></div><button className="text-button" onClick={refreshAutomationRuns}>Refresh</button></div>
            {automationRuns.length > 0 ? <div className="automation-list">
              {automationRuns.map((run) => <article className="automation-row" key={run.id}>
                <div className="automation-copy"><strong>{run.ruleName}</strong><small>{run.eventType.replaceAll(".", " ")} · {new Date(run.startedAtUnixMs).toLocaleString()}</small><small>Total duration · {formatDuration(run.startedAtUnixMs, run.finishedAtUnixMs)}{run.status === "running" ? " · ongoing" : ""}</small>{run.error && <small className="run-error">{run.error}</small>}</div>
                <span className={run.status === "succeeded" ? "connection-pill ready" : run.status === "failed" || run.status === "interrupted" ? "connection-pill failed" : "connection-pill"}>{run.status.toUpperCase()}</span>
                <button className="text-button" onClick={() => toggleAttempts(run.id)}>{expandedRunId === run.id ? "Hide attempts" : "Attempts"}</button>
                {run.status === "interrupted" && <button className="text-button" onClick={() => retryAutomation(run.id)}>Retry</button>}
                {expandedRunId === run.id && <div className="automation-attempts">
                  {(automationAttempts[run.id] ?? []).map((attempt) => <div className="automation-attempt" key={attempt.id}>
                    <strong>Attempt {attempt.attemptNumber}</strong>
                    <span>{attempt.status.toUpperCase()}</span>
                    <small>{new Date(attempt.startedAtUnixMs).toLocaleString()}</small>
                    <small>Duration · {formatDuration(attempt.startedAtUnixMs, attempt.finishedAtUnixMs)}{attempt.status === "running" ? " · ongoing" : ""}</small>
                    {attempt.error && <small className="run-error">{attempt.error}</small>}
                    {attempt.failureCode && <small>Failure code · {attempt.failureCode}</small>}
                    {attempt.retryable !== null && <small>Integration retry contract · {attempt.retryable ? "retryable" : "not retryable"}</small>}
                  </div>)}
                </div>}
              </article>)}
            </div> : <p className="automation-empty">No executions recorded yet. History appears when matching events arrive.</p>}
          </section>

          <section className="panel integrations-panel" id="obs">
            <div className="panel-header"><div><h3>Your connections</h3><p>Roktan works with the tools you already use.</p></div><button className="text-button">Manage connections ↗</button></div>
            <div className="connection-row"><div className="connection-logo">◉</div><div className="connection-copy"><strong>OBS Studio</strong><small>Scenes and live production control</small></div><span className={connected ? "connection-pill ready" : "connection-pill"}>{connected ? "READY" : "NOT CONNECTED"}</span></div>
            <div className="connection-row disabled-row"><div className="connection-logo generic">＋</div><div className="connection-copy"><strong>More integrations</strong><small>Chat, alerts, avatars and creator services</small></div><span className="connection-pill planned">PLANNED</span></div>
          </section>

          {error && <div className="error-banner" role="alert">{error}</div>}
          {!isDesktop() && <div className="notice"><strong>Preview mode</strong><span>The desktop bridge is not attached in browser preview. Launch the Tauri desktop app to enable native integrations.</span></div>}
          <footer>ROKTAN <span>·</span> CREATOR WORKSPACE <span className="footer-right">LOCAL DATA · PRIVATE BY DEFAULT</span></footer>
        </section>
      </main>
    </div>
  );
}
