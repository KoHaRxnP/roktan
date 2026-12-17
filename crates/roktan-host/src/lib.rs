//! Composition root for the local Roktan application runtime.
//!
//! The host connects the existing OBS adapter, integration runtime, event
//! ingestion use case, and SQLite store. It deliberately delegates OBS
//! protocol handling to the adapter instead of reimplementing it.

use roktan_application::{
    AutomationCheckpointRepository, AutomationFailureMetadata, AutomationRepository,
    AutomationRepositoryError, AutomationRetryPolicy, AutomationRetrySchedule,
    AutomationRetryScheduleRepository, AutomationRun, AutomationRunRepository,
    AutomationRunRepositoryError, AutomationRunStatus, AutomationUseCaseError,
    CreateAutomationRule, CreateWorkspace, CreateWorkspaceError, EventJournal,
    IngestIntegrationEvents, IngestIntegrationEventsError, ListAutomationRules,
    SetAutomationEnabled, WorkspaceRepository, WorkspaceRepositoryError,
};
use roktan_core::Id;
use roktan_domain::{AutomationAction, AutomationRule, RetrySafety};
use roktan_events::{EventEnvelope, EventRouter, EventRouterError};
use roktan_integration::{
    Capability, IntegrationActionDescriptor, IntegrationActionRetrySafety, IntegrationCommand,
    IntegrationContractError,
    IntegrationError,
};
use roktan_obs::ObsAdapterConfig;
use roktan_runtime::{IntegrationRuntime, IntegrationSnapshot, RuntimeError};
use roktan_storage::{SqliteStore, SqliteStoreError};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thiserror::Error;

const OBS_INTEGRATION_ID: &str = "obs.core";
const EVENT_BATCH_SIZE: usize = 64;
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Owns the local application services and supervises event ingestion.
pub struct RoktanHost {
    store: Arc<SqliteStore>,
    workspace_id: Id,
    runtime: Arc<IntegrationRuntime>,
    router: EventRouter,
    stop_requested: Arc<AtomicBool>,
    ingestion_worker: Option<JoinHandle<()>>,
    last_ingestion_error: Arc<Mutex<Option<String>>>,
}

impl RoktanHost {
    /// Opens an existing workspace from a SQLite database.
    pub fn open(
        database_path: impl AsRef<Path>,
        workspace_id: Id,
        obs_config: ObsAdapterConfig,
    ) -> Result<Self, HostError> {
        let store = Arc::new(SqliteStore::open(database_path)?);
        Self::new(store, workspace_id, obs_config)
    }

    /// Creates a first workspace in a database and returns its ready-to-start host.
    pub fn create_workspace(
        database_path: impl AsRef<Path>,
        workspace_name: impl Into<String>,
        obs_config: ObsAdapterConfig,
    ) -> Result<(Self, roktan_domain::Workspace), HostError> {
        let store = Arc::new(SqliteStore::open(database_path)?);
        let workspace = CreateWorkspace::new(store.as_ref()).execute(workspace_name)?;
        let host = Self::new(Arc::clone(&store), workspace.id(), obs_config)?;
        Ok((host, workspace))
    }

    /// Composes the existing storage, runtime, and OBS adapter for one workspace.
    pub fn new(
        store: Arc<SqliteStore>,
        workspace_id: Id,
        obs_config: ObsAdapterConfig,
    ) -> Result<Self, HostError> {
        if store.get(workspace_id)?.is_none() {
            return Err(HostError::WorkspaceNotFound(workspace_id));
        }

        let runtime = Arc::new(IntegrationRuntime::new());
        let adapter = roktan_obs::ObsAdapter::new(obs_config)?;
        runtime.register(Box::new(adapter))?;

        Ok(Self {
            store,
            workspace_id,
            runtime,
            router: EventRouter::new(),
            stop_requested: Arc::new(AtomicBool::new(false)),
            ingestion_worker: None,
            last_ingestion_error: Arc::new(Mutex::new(None)),
        })
    }

    /// Starts OBS and the background event-ingestion loop.
    pub fn start(&mut self) -> Result<(), HostError> {
        if self.ingestion_worker.is_some() {
            return Err(HostError::AlreadyStarted);
        }

        self.runtime.start(OBS_INTEGRATION_ID, self.workspace_id)?;
        let interrupted_at = match now_unix_ms() {
            Ok(timestamp) => timestamp,
            Err(error) => {
                let _ = self.runtime.stop(OBS_INTEGRATION_ID);
                return Err(HostError::WorkerStart(error));
            }
        };
        if let Err(error) = AutomationRunRepository::interrupt_running(
            self.store.as_ref(),
            self.workspace_id,
            interrupted_at,
        ) {
            let _ = self.runtime.stop(OBS_INTEGRATION_ID);
            return Err(HostError::AutomationRunRepository(error));
        }
        self.stop_requested.store(false, Ordering::Release);

        let store = Arc::clone(&self.store);
        let workspace_id = self.workspace_id;
        let runtime = Arc::clone(&self.runtime);
        let router = self.router.clone();
        let stop_requested = Arc::clone(&self.stop_requested);
        let last_error = Arc::clone(&self.last_ingestion_error);

        let worker = thread::Builder::new()
            .name("roktan-event-ingestion".into())
            .spawn(move || {
                let ingestion =
                    IngestIntegrationEvents::new(store.as_ref(), runtime.as_ref(), router);
                let mut automation_sequence =
                    match AutomationCheckpointRepository::load(store.as_ref(), workspace_id) {
                        Ok(sequence) => sequence,
                        Err(error) => {
                            if let Ok(mut last_error) = last_error.lock() {
                                *last_error = Some(error.to_string());
                            }
                            0
                        }
                    };

                while !stop_requested.load(Ordering::Acquire) {
                    match EventJournal::read_after(
                        store.as_ref(),
                        workspace_id,
                        automation_sequence,
                        EVENT_BATCH_SIZE,
                    ) {
                        Ok(entries) => {
                            for entry in entries {
                                match execute_automations_for_event(
                                    store.as_ref(),
                                    runtime.as_ref(),
                                    entry.event(),
                                ) {
                                    Ok((_, action_errors)) => {
                                        match AutomationCheckpointRepository::save(
                                            store.as_ref(),
                                            workspace_id,
                                            entry.sequence(),
                                        ) {
                                            Ok(()) => {
                                                automation_sequence = entry.sequence();
                                                if !action_errors.is_empty() {
                                                    if let Ok(mut last_error) = last_error.lock() {
                                                        *last_error =
                                                            Some(action_errors.join("; "));
                                                    }
                                                }
                                            }
                                            Err(error) => {
                                                if let Ok(mut last_error) = last_error.lock() {
                                                    *last_error = Some(error.to_string());
                                                }
                                                break;
                                            }
                                        }
                                    }
                                    Err(error) => {
                                        if let Ok(mut last_error) = last_error.lock() {
                                            *last_error = Some(error);
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        Err(error) => {
                            if let Ok(mut last_error) = last_error.lock() {
                                *last_error = Some(error.to_string());
                            }
                        }
                    }

                    match process_due_automation_retries(
                        store.as_ref(),
                        runtime.as_ref(),
                        workspace_id,
                    ) {
                        Ok(errors) if !errors.is_empty() => {
                            if let Ok(mut last_error) = last_error.lock() {
                                *last_error = Some(errors.join("; "));
                            }
                        }
                        Ok(_) => {}
                        Err(error) => {
                            if let Ok(mut last_error) = last_error.lock() {
                                *last_error = Some(error);
                            }
                        }
                    }

                    if let Err(error) = ingestion.execute(OBS_INTEGRATION_ID, EVENT_BATCH_SIZE) {
                        if let Ok(mut last_error) = last_error.lock() {
                            *last_error = Some(error.to_string());
                        }
                    }
                    thread::sleep(EVENT_POLL_INTERVAL);
                }
            });

        match worker {
            Ok(worker) => {
                self.ingestion_worker = Some(worker);
                Ok(())
            }
            Err(error) => {
                let _ = self.runtime.stop(OBS_INTEGRATION_ID);
                Err(HostError::WorkerStart(error.to_string()))
            }
        }
    }

    /// Stops event ingestion before stopping the integration worker.
    pub fn stop(&mut self) -> Result<(), HostError> {
        self.stop_requested.store(true, Ordering::Release);
        if let Some(worker) = self.ingestion_worker.take() {
            if worker.join().is_err() {
                let _ = self.runtime.stop(OBS_INTEGRATION_ID);
                return Err(HostError::WorkerPanicked);
            }
            self.runtime.stop(OBS_INTEGRATION_ID)?;
        }
        Ok(())
    }

    /// Subscribes to newly ingested events. Historical events are read from the journal.
    pub fn subscribe(&self) -> Result<std::sync::mpsc::Receiver<EventEnvelope>, HostError> {
        Ok(self.router.subscribe()?)
    }

    /// Reads durable events after a journal sequence number.
    pub fn read_events_after(
        &self,
        sequence: i64,
        limit: usize,
    ) -> Result<Vec<roktan_application::EventJournalEntry>, HostError> {
        Ok(self.store.read_after(self.workspace_id, sequence, limit)?)
    }

    /// Returns the current OBS integration state and its declared capabilities.
    pub fn obs_snapshot(&self) -> Result<IntegrationSnapshot, HostError> {
        Ok(self.runtime.snapshot(OBS_INTEGRATION_ID)?)
    }

    /// Requests the current OBS scene list through the existing adapter.
    pub fn list_scenes(&self) -> Result<Value, HostError> {
        self.execute_obs("scene.list.read", json!({}))
    }

    /// Switches the OBS program scene through the existing adapter.
    pub fn switch_scene(&self, scene_name: impl Into<String>) -> Result<Value, HostError> {
        self.execute_obs("scene.switch", json!({ "scene_name": scene_name.into() }))
    }

    /// Creates an enabled event-triggered automation rule in this host's workspace.
    pub fn create_automation_rule(
        &self,
        name: impl Into<String>,
        event_type: impl Into<String>,
        action: AutomationAction,
    ) -> Result<AutomationRule, HostError> {
        Ok(CreateAutomationRule::new(self.store.as_ref()).execute(
            self.workspace_id,
            name,
            event_type,
            action,
        )?)
    }

    /// Lists automation rules belonging only to this host's workspace.
    pub fn list_automation_rules(&self) -> Result<Vec<AutomationRule>, HostError> {
        Ok(ListAutomationRules::new(self.store.as_ref()).execute(self.workspace_id)?)
    }

    /// Enables or disables a rule. Returns None when it is not in this workspace.
    pub fn set_automation_enabled(
        &self,
        rule_id: Id,
        enabled: bool,
    ) -> Result<Option<AutomationRule>, HostError> {
        Ok(SetAutomationEnabled::new(self.store.as_ref()).execute(
            self.workspace_id,
            rule_id,
            enabled,
        )?)
    }

    /// Lists recent automation executions for this workspace.
    pub fn list_automation_runs(&self, limit: usize) -> Result<Vec<AutomationRun>, HostError> {
        Ok(AutomationRunRepository::list(
            self.store.as_ref(),
            self.workspace_id,
            limit,
        )?)
    }

    pub fn list_automation_attempts(
        &self,
        run_id: Id,
    ) -> Result<Vec<roktan_application::AutomationRunAttempt>, HostError> {
        Ok(AutomationRunRepository::list_attempts(
            self.store.as_ref(),
            self.workspace_id,
            run_id,
        )?)
    }

    /// Retries an interrupted idempotent run using its persisted action snapshot, never the live rule.
    pub fn retry_automation_run(&self, run_id: Id) -> Result<AutomationRun, HostError> {
        let run = AutomationRunRepository::list(self.store.as_ref(), self.workspace_id, 500)?
            .into_iter()
            .find(|run| run.id() == run_id)
            .ok_or(HostError::AutomationRunNotFound(run_id))?;
        if run.status() != AutomationRunStatus::Interrupted {
            return Err(HostError::AutomationRetryRejected(
                "only interrupted runs can be retried".into(),
            ));
        }
        let action = AutomationRunRepository::retry_interrupted(
            self.store.as_ref(),
            self.workspace_id,
            run_id,
            Id::new(),
            now_unix_ms().map_err(HostError::WorkerStart)?,
        )?
        .ok_or(HostError::AutomationRunNotFound(run_id))?;
        // A previous attempt may have changed OBS successfully but lost its
        // response before the run was persisted. Read the authoritative state
        // before repeating the state-setting action.
        let result = if automation_action_is_satisfied(self.runtime.as_ref(), &action) {
            Ok(())
        } else {
            execute_automation_action(self.runtime.as_ref(), &action)
                .map_err(|error| error.to_string())
        };
        match result {
            Ok(()) => AutomationRunRepository::finish(
                self.store.as_ref(),
                self.workspace_id,
                run.rule_id(),
                run.event_id(),
                AutomationRunStatus::Succeeded,
                now_unix_ms().map_err(HostError::WorkerStart)?,
                None,
            )?,
            Err(error) => {
                AutomationRunRepository::finish(
                    self.store.as_ref(),
                    self.workspace_id,
                    run.rule_id(),
                    run.event_id(),
                    AutomationRunStatus::Failed,
                    now_unix_ms().map_err(HostError::WorkerStart)?,
                    Some(&error),
                )?;
                return Err(HostError::AutomationRetryFailed(error));
            }
        }
        AutomationRunRepository::list(self.store.as_ref(), self.workspace_id, 500)?
            .into_iter()
            .find(|item| item.id() == run_id)
            .ok_or(HostError::AutomationRunNotFound(run_id))
    }

    /// Returns the most recent background-ingestion error, if any.
    pub fn last_ingestion_error(&self) -> Option<String> {
        self.last_ingestion_error
            .lock()
            .ok()
            .and_then(|error| error.clone())
    }

    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }

    fn execute_obs(&self, capability: &str, input: Value) -> Result<Value, HostError> {
        let capability = Capability::new(capability)?;
        let command = IntegrationCommand::new(Id::new(), capability, input);
        let response = self.runtime.execute(OBS_INTEGRATION_ID, command)?;
        Ok(response.output().clone())
    }
}

fn now_unix_ms() -> Result<i64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "system clock is before the Unix epoch".to_owned())?
        .as_millis()
        .try_into()
        .map_err(|_| "system timestamp overflowed".to_owned())
}

/// Executes durable retry schedules. Claiming the next attempt and consuming its
/// schedule are atomic in the storage adapter; the external action runs only after
/// that claim has committed.
fn process_due_automation_retries(
    store: &SqliteStore,
    runtime: &IntegrationRuntime,
    workspace_id: Id,
) -> Result<Vec<String>, String> {
    const RETRY_BATCH_SIZE: usize = 32;
    let now = now_unix_ms()?;
    let schedules =
        AutomationRetryScheduleRepository::list_due(store, workspace_id, now, RETRY_BATCH_SIZE)
            .map_err(|error| error.to_string())?;
    let policy = AutomationRetryPolicy::new(4, 1_000, 60_000).map_err(|error| error.to_string())?;
    let mut errors = Vec::new();

    for schedule in schedules {
        let action = AutomationRunRepository::start_scheduled_retry(
            store,
            workspace_id,
            schedule.run_id(),
            Id::new(),
            schedule.next_attempt_number(),
            now,
        )
        .map_err(|error| error.to_string())?;
        let Some(action) = action else {
            continue;
        };

        let run = AutomationRunRepository::list(store, workspace_id, 500)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|run| run.id() == schedule.run_id())
            .ok_or_else(|| "automation run disappeared during retry".to_owned())?;
        // A timeout can mean the OBS command took effect even though its
        // response never reached Roktan. Reconcile against OBS before retrying.
        let action_result = if automation_action_is_satisfied(runtime, &action) {
            Ok(())
        } else {
            execute_automation_action(runtime, &action)
        };
        match action_result {
            Ok(()) => {
                AutomationRunRepository::finish(
                    store,
                    workspace_id,
                    run.rule_id(),
                    run.event_id(),
                    AutomationRunStatus::Succeeded,
                    now_unix_ms()?,
                    None,
                )
                .map_err(|error| error.to_string())?;
            }
            Err(runtime_error) => {
                let integration_error = runtime_error.integration_error();
                let failure_code = integration_error.map(|error| error.code());
                let retryable = integration_error.map(|error| error.is_retryable());
                let finished_at = now_unix_ms()?;
                let message = format!("Scheduled automation retry failed: {runtime_error}");
                let attempts =
                    AutomationRunRepository::list_attempts(store, workspace_id, schedule.run_id())
                        .map_err(|error| error.to_string())?;
                let completed_attempts = u32::try_from(attempts.len())
                    .map_err(|_| "automation attempt count overflowed".to_owned())?;
                let retry_safety = automation_action_retry_safety(runtime, &action);
                let next_schedule = policy
                    .next_retry_at_with_safety(
                        retry_safety,
                        retryable,
                        completed_attempts,
                        finished_at,
                    )
                    .map_err(|error| error.to_string())?
                    .map(|due_at| {
                        let next_attempt_number = completed_attempts
                            .checked_add(1)
                            .ok_or_else(|| "automation attempt number overflowed".to_owned())?;
                        AutomationRetrySchedule::new(
                            schedule.run_id(),
                            workspace_id,
                            due_at,
                            next_attempt_number,
                            finished_at,
                        )
                        .map_err(|error| error.to_string())
                    })
                    .transpose()?;
                AutomationRunRepository::finish_with_failure_and_schedule(
                    store,
                    workspace_id,
                    run.rule_id(),
                    run.event_id(),
                    finished_at,
                    &message,
                    AutomationFailureMetadata {
                        failure_code,
                        retryable,
                    },
                    next_schedule.as_ref(),
                )
                .map_err(|error| error.to_string())?;
                errors.push(message);
            }
        }
    }
    Ok(errors)
}

/// Resolve retry safety from the registered integration action contract.
/// Missing discovery data is treated as manual-only (fail closed).
fn automation_action_retry_safety(
    runtime: &IntegrationRuntime,
    action: &AutomationAction,
) -> RetrySafety {
    let action_id = match action {
        AutomationAction::SwitchObsScene { .. } => "obs.scene_switch",
    };
    let Ok(actions) = runtime.actions(OBS_INTEGRATION_ID) else {
        return RetrySafety::ManualOnly;
    };
    let Some(descriptor) = actions.into_iter().find(|item| item.id() == action_id) else {
        return RetrySafety::ManualOnly;
    };
    match descriptor.retry_safety() {
        IntegrationActionRetrySafety::Idempotent => RetrySafety::Idempotent,
        IntegrationActionRetrySafety::AtMostOnce => RetrySafety::AtMostOnce,
        IntegrationActionRetrySafety::ManualOnly => RetrySafety::ManualOnly,
    }
}

/// Checks whether the desired external state is already present. This is
/// intentionally best-effort: if OBS cannot be queried, the caller falls back
/// to executing the idempotent state-setting action and records its real result.
fn automation_action_is_satisfied(runtime: &IntegrationRuntime, action: &AutomationAction) -> bool {
    match action {
        AutomationAction::SwitchObsScene { scene_name } => {
            let Ok(capability) = Capability::new("scene.list.read") else {
                return false;
            };
            let command = IntegrationCommand::new(
                Id::new(),
                capability,
                json!({ "desired_program_scene_name": scene_name }),
            );
            matches!(
                runtime.reconcile(OBS_INTEGRATION_ID, command),
                Ok(Some(true))
            )
        }
    }
}

fn execute_automation_action(
    runtime: &IntegrationRuntime,
    action: &AutomationAction,
) -> Result<(), RuntimeError> {
    match action {
        AutomationAction::SwitchObsScene { scene_name } => {
            let capability = Capability::new("scene.switch").expect("static capability is valid");
            let command =
                IntegrationCommand::new(Id::new(), capability, json!({ "scene_name": scene_name }));
            runtime.execute(OBS_INTEGRATION_ID, command).map(|_| ())
        }
    }
}

/// Evaluates exact-match rules only after their triggering events have been journaled.
/// Action failures are surfaced through the host's ingestion error status; the triggering
/// event remains durable even when an external action fails.
fn execute_automations_for_event(
    store: &SqliteStore,
    runtime: &IntegrationRuntime,
    event: &EventEnvelope,
) -> Result<(usize, Vec<String>), String> {
    let rules = AutomationRepository::list(store, event.workspace_id())
        .map_err(|error| error.to_string())?;
    let mut executed = 0;
    let mut action_errors = Vec::new();

    for rule in rules.iter().filter(|rule| rule.matches(event.event_type())) {
        let started_at = now_unix_ms()?;
        let run = AutomationRun::started(
            Id::new(),
            event.workspace_id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            started_at,
        )
        .with_action_snapshot(Some(rule.action().clone()));
        if !AutomationRunRepository::claim(store, &run).map_err(|error| error.to_string())? {
            continue;
        }

        let action_result = if automation_action_is_satisfied(runtime, rule.action()) {
            Ok(())
        } else {
            execute_automation_action(runtime, rule.action())
        };

        match action_result {
            Ok(()) => {
                AutomationRunRepository::finish(
                    store,
                    event.workspace_id(),
                    rule.id(),
                    event.id(),
                    AutomationRunStatus::Succeeded,
                    now_unix_ms()?,
                    None,
                )
                .map_err(|error| error.to_string())?;
                executed += 1;
            }
            Err(runtime_error) => {
                let integration_error = runtime_error.integration_error();
                let failure_code = integration_error.map(|error| error.code());
                let retryable = integration_error.map(|error| error.is_retryable());
                let error = format!("Automation '{}' failed: {runtime_error}", rule.name());
                let failed_at = now_unix_ms()?;
                let attempts =
                    AutomationRunRepository::list_attempts(store, event.workspace_id(), run.id())
                        .map_err(|attempt_error| {
                        format!("{error}; could not read attempts: {attempt_error}")
                    })?;
                let completed_attempts = u32::try_from(attempts.len())
                    .map_err(|_| "automation attempt count overflowed".to_owned())?;
                let policy = AutomationRetryPolicy::new(4, 1_000, 60_000)
                    .map_err(|policy_error| policy_error.to_string())?;
                let retry_safety = automation_action_retry_safety(runtime, rule.action());
                let next_schedule = policy
                    .next_retry_at_with_safety(
                        retry_safety,
                        retryable,
                        completed_attempts,
                        failed_at,
                    )
                    .map_err(|policy_error| policy_error.to_string())?
                    .map(|due_at| {
                        let next_attempt_number = completed_attempts
                            .checked_add(1)
                            .ok_or_else(|| "automation attempt number overflowed".to_owned())?;
                        AutomationRetrySchedule::new(
                            run.id(),
                            event.workspace_id(),
                            due_at,
                            next_attempt_number,
                            failed_at,
                        )
                        .map_err(|schedule_error| schedule_error.to_string())
                    })
                    .transpose()?;
                AutomationRunRepository::finish_with_failure_and_schedule(
                    store,
                    event.workspace_id(),
                    rule.id(),
                    event.id(),
                    failed_at,
                    &error,
                    AutomationFailureMetadata {
                        failure_code,
                        retryable,
                    },
                    next_schedule.as_ref(),
                )
                .map_err(|finish_error| {
                    format!("{error}; could not persist failure and retry schedule: {finish_error}")
                })?;
                action_errors.push(error);
            }
        }
    }

    Ok((executed, action_errors))
}

impl Drop for RoktanHost {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[derive(Debug, Error)]
pub enum HostError {
    #[error(transparent)]
    Storage(#[from] SqliteStoreError),
    #[error(transparent)]
    Workspace(#[from] WorkspaceRepositoryError),
    #[error(transparent)]
    CreateWorkspace(#[from] CreateWorkspaceError),
    #[error(transparent)]
    AutomationRepository(#[from] AutomationRepositoryError),
    #[error(transparent)]
    AutomationRunRepository(#[from] AutomationRunRepositoryError),
    #[error(transparent)]
    Automation(#[from] AutomationUseCaseError),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error(transparent)]
    Integration(#[from] IntegrationError),
    #[error(transparent)]
    IntegrationContract(#[from] IntegrationContractError),
    #[error(transparent)]
    EventRouter(#[from] EventRouterError),
    #[error(transparent)]
    EventIngestion(#[from] IngestIntegrationEventsError),
    #[error("workspace does not exist: {0}")]
    WorkspaceNotFound(Id),
    #[error("automation run does not exist in this workspace: {0}")]
    AutomationRunNotFound(Id),
    #[error("automation retry was rejected: {0}")]
    AutomationRetryRejected(String),
    #[error("automation retry failed: {0}")]
    AutomationRetryFailed(String),
    #[error("Roktan host is already started")]
    AlreadyStarted,
    #[error("could not start event-ingestion worker: {0}")]
    WorkerStart(String),
    #[error("event-ingestion worker panicked")]
    WorkerPanicked,
}

#[cfg(test)]
mod tests {
    use super::*;
    use roktan_application::{
        AutomationRepository, AutomationRetryScheduleRepository, AutomationRunRepository,
        EventJournal, WorkspaceRepository,
    };
    use roktan_domain::{AutomationRule, Workspace};
    use roktan_integration::{
        IntegrationAdapter, IntegrationContext, IntegrationDescriptor, IntegrationResponse,
        IntegrationState,
    };
    use std::sync::atomic::AtomicUsize;

    struct SuccessfulObsAdapter {
        descriptor: IntegrationDescriptor,
        capabilities: Vec<Capability>,
        state: IntegrationState,
        executions: Arc<AtomicUsize>,
        fail_retryably: bool,
        current_scene: String,
    }

    impl SuccessfulObsAdapter {
        fn new(executions: Arc<AtomicUsize>, fail_retryably: bool) -> Self {
            Self {
                descriptor: IntegrationDescriptor::new("obs.core", "Test OBS", 1).unwrap(),
                capabilities: vec![
                    Capability::new("scene.switch").unwrap(),
                    Capability::new("scene.list.read").unwrap(),
                ],
                state: IntegrationState::Stopped,
                executions,
                fail_retryably,
                current_scene: "Other scene".into(),
            }
        }
    }

    impl IntegrationAdapter for SuccessfulObsAdapter {
        fn descriptor(&self) -> &IntegrationDescriptor {
            &self.descriptor
        }

        fn capabilities(&self) -> &[Capability] {
            &self.capabilities
        }

        fn actions(&self) -> Vec<IntegrationActionDescriptor> {
            vec![IntegrationActionDescriptor::new(
                "obs.scene_switch",
                "Switch scene",
                1,
                Capability::new("scene.switch").unwrap(),
                json!({
                    "type": "object",
                    "properties": {"scene_name": {"type": "string"}},
                    "required": ["scene_name"],
                    "additionalProperties": false
                }),
                IntegrationActionRetrySafety::Idempotent,
            )
            .unwrap()]
        }

        fn state(&self) -> IntegrationState {
            self.state
        }

        fn start(&mut self, _context: IntegrationContext) -> Result<(), IntegrationError> {
            self.state = IntegrationState::Ready;
            Ok(())
        }

        fn stop(&mut self) -> Result<(), IntegrationError> {
            self.state = IntegrationState::Stopped;
            Ok(())
        }

        fn execute(
            &mut self,
            command: IntegrationCommand,
        ) -> Result<roktan_integration::IntegrationResponse, IntegrationError> {
            if command.capability().as_str() == "scene.list.read" {
                return Ok(IntegrationResponse::new(
                    command.request_id(),
                    json!({ "current_program_scene_name": self.current_scene }),
                ));
            }
            self.executions.fetch_add(1, Ordering::SeqCst);
            if self.fail_retryably {
                return Err(IntegrationError::new(
                    "connection.timeout",
                    "Test connection timed out",
                    true,
                )
                .unwrap());
            }
            Ok(IntegrationResponse::new(
                command.request_id(),
                json!({ "ok": true }),
            ))
        }

        fn reconcile(
            &mut self,
            command: IntegrationCommand,
        ) -> Result<Option<bool>, IntegrationError> {
            if command.capability().as_str() != "scene.list.read" {
                return Ok(None);
            }
            let desired_scene = command
                .input()
                .get("desired_program_scene_name")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    IntegrationError::new(
                        "test.invalid_reconciliation_target",
                        "Missing desired scene",
                        false,
                    )
                    .unwrap()
                })?;
            Ok(Some(self.current_scene == desired_scene))
        }
    }

    fn config() -> ObsAdapterConfig {
        ObsAdapterConfig::new("ws://127.0.0.1:4455", None, 33).unwrap()
    }

    #[test]
    fn due_retry_executes_snapshot_and_completes_existing_run() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();

        let action = AutomationAction::SwitchObsScene {
            scene_name: "Snapshot scene".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            2,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            3,
            "test",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &event).unwrap();

        let started_at = now_unix_ms().unwrap().saturating_sub(10);
        let run = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            started_at,
        )
        .with_action_snapshot(Some(action));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());

        let failed_at = now_unix_ms().unwrap();
        let due_at = failed_at;
        let schedule =
            AutomationRetrySchedule::new(run.id(), workspace.id(), due_at, 2, failed_at).unwrap();
        AutomationRunRepository::finish_with_failure_and_schedule(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            failed_at,
            "temporary failure",
            AutomationFailureMetadata {
                failure_code: Some("connection.timeout"),
                retryable: Some(true),
            },
            Some(&schedule),
        )
        .unwrap();

        let executions = Arc::new(AtomicUsize::new(0));
        let runtime = IntegrationRuntime::new();
        runtime
            .register(Box::new(SuccessfulObsAdapter::new(
                Arc::clone(&executions),
                false,
            )))
            .unwrap();
        runtime.start(OBS_INTEGRATION_ID, workspace.id()).unwrap();

        let errors = process_due_automation_retries(&store, &runtime, workspace.id()).unwrap();
        assert!(errors.is_empty());
        assert_eq!(executions.load(Ordering::SeqCst), 1);

        let persisted_runs = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(persisted_runs.len(), 1);
        assert_eq!(persisted_runs[0].id(), run.id());
        assert_eq!(persisted_runs[0].status(), AutomationRunStatus::Succeeded);

        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Succeeded);
        assert!(AutomationRetryScheduleRepository::list_due(
            &store,
            workspace.id(),
            now_unix_ms().unwrap(),
            10,
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn due_retry_reconciles_already_active_obs_scene_without_repeating_action() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();

        let action = AutomationAction::SwitchObsScene {
            scene_name: "Already active".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            2,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            3,
            "test",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &event).unwrap();
        let run = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            now_unix_ms().unwrap().saturating_sub(10),
        )
        .with_action_snapshot(Some(action));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());
        let failed_at = now_unix_ms().unwrap();
        let schedule =
            AutomationRetrySchedule::new(run.id(), workspace.id(), failed_at, 2, failed_at)
                .unwrap();
        AutomationRunRepository::finish_with_failure_and_schedule(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            failed_at,
            "OBS response was lost after the scene changed",
            AutomationFailureMetadata {
                failure_code: Some("obs.request_timeout"),
                retryable: Some(true),
            },
            Some(&schedule),
        )
        .unwrap();

        let executions = Arc::new(AtomicUsize::new(0));
        let mut adapter = SuccessfulObsAdapter::new(Arc::clone(&executions), false);
        adapter.current_scene = "Already active".into();
        let runtime = IntegrationRuntime::new();
        runtime.register(Box::new(adapter)).unwrap();
        runtime.start("obs.core", workspace.id()).unwrap();

        assert!(
            process_due_automation_retries(&store, &runtime, workspace.id())
                .unwrap()
                .is_empty()
        );
        assert_eq!(executions.load(Ordering::SeqCst), 0);
        let persisted = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(persisted[0].status(), AutomationRunStatus::Succeeded);
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Succeeded);
        assert!(
            AutomationRetryScheduleRepository::list_due(&store, workspace.id(), i64::MAX, 10,)
                .unwrap()
                .is_empty()
        );

        runtime.stop("obs.core").unwrap();
    }

    #[test]
    fn failed_scheduled_retry_persists_next_backoff_schedule_atomically() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Snapshot scene".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            2,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            3,
            "test",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &event).unwrap();

        let started_at = now_unix_ms().unwrap().saturating_sub(20);
        let run = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            started_at,
        )
        .with_action_snapshot(Some(action));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());
        let failed_at = now_unix_ms().unwrap();
        let schedule =
            AutomationRetrySchedule::new(run.id(), workspace.id(), failed_at, 2, failed_at)
                .unwrap();
        AutomationRunRepository::finish_with_failure_and_schedule(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            failed_at,
            "initial temporary failure",
            AutomationFailureMetadata {
                failure_code: Some("connection.timeout"),
                retryable: Some(true),
            },
            Some(&schedule),
        )
        .unwrap();

        let executions = Arc::new(AtomicUsize::new(0));
        let runtime = IntegrationRuntime::new();
        runtime
            .register(Box::new(SuccessfulObsAdapter::new(
                Arc::clone(&executions),
                true,
            )))
            .unwrap();
        runtime.start(OBS_INTEGRATION_ID, workspace.id()).unwrap();

        let errors = process_due_automation_retries(&store, &runtime, workspace.id()).unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(executions.load(Ordering::SeqCst), 1);

        let runs = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].id(), run.id());
        assert_eq!(runs[0].status(), AutomationRunStatus::Failed);
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Failed);
        assert_eq!(attempts[1].failure_code(), Some("connection.timeout"));
        assert_eq!(attempts[1].retryable(), Some(true));

        let schedules =
            AutomationRetryScheduleRepository::list_due(&store, workspace.id(), i64::MAX, 10)
                .unwrap();
        assert_eq!(schedules.len(), 1);
        assert_eq!(schedules[0].run_id(), run.id());
        assert_eq!(schedules[0].next_attempt_number(), 3);
        assert!(schedules[0].due_at_unix_ms() > failed_at);
    }

    #[test]
    fn scheduled_retry_survives_store_reopen_and_executes() {
        let database_path =
            std::env::temp_dir().join(format!("roktan-retry-recovery-{}.sqlite", Id::new()));
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Recovered snapshot".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            2,
        )
        .unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            3,
            "test",
            json!({}),
        )
        .unwrap();
        let run = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            now_unix_ms().unwrap().saturating_sub(20),
        )
        .with_action_snapshot(Some(action));

        {
            let store = SqliteStore::open(&database_path).unwrap();
            WorkspaceRepository::insert(&store, &workspace).unwrap();
            AutomationRepository::insert(&store, &rule).unwrap();
            EventJournal::append(&store, &event).unwrap();
            assert!(AutomationRunRepository::claim(&store, &run).unwrap());

            let failed_at = now_unix_ms().unwrap();
            let schedule =
                AutomationRetrySchedule::new(run.id(), workspace.id(), failed_at, 2, failed_at)
                    .unwrap();
            AutomationRunRepository::finish_with_failure_and_schedule(
                &store,
                workspace.id(),
                rule.id(),
                event.id(),
                failed_at,
                "temporary failure before process restart",
                AutomationFailureMetadata {
                    failure_code: Some("connection.timeout"),
                    retryable: Some(true),
                },
                Some(&schedule),
            )
            .unwrap();
        }

        let reopened_store = SqliteStore::open(&database_path).unwrap();
        let persisted_schedules = AutomationRetryScheduleRepository::list_due(
            &reopened_store,
            workspace.id(),
            i64::MAX,
            10,
        )
        .unwrap();
        assert_eq!(persisted_schedules.len(), 1);
        assert_eq!(persisted_schedules[0].run_id(), run.id());
        assert_eq!(persisted_schedules[0].next_attempt_number(), 2);

        let executions = Arc::new(AtomicUsize::new(0));
        let runtime = IntegrationRuntime::new();
        runtime
            .register(Box::new(SuccessfulObsAdapter::new(
                Arc::clone(&executions),
                false,
            )))
            .unwrap();
        runtime.start(OBS_INTEGRATION_ID, workspace.id()).unwrap();

        let errors =
            process_due_automation_retries(&reopened_store, &runtime, workspace.id()).unwrap();
        assert!(errors.is_empty());
        assert_eq!(executions.load(Ordering::SeqCst), 1);

        let persisted_runs =
            AutomationRunRepository::list(&reopened_store, workspace.id(), 10).unwrap();
        assert_eq!(persisted_runs.len(), 1);
        assert_eq!(persisted_runs[0].id(), run.id());
        assert_eq!(persisted_runs[0].status(), AutomationRunStatus::Succeeded);
        let attempts =
            AutomationRunRepository::list_attempts(&reopened_store, workspace.id(), run.id())
                .unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Succeeded);
        assert!(AutomationRetryScheduleRepository::list_due(
            &reopened_store,
            workspace.id(),
            i64::MAX,
            10,
        )
        .unwrap()
        .is_empty());

        drop(reopened_store);
        std::fs::remove_file(database_path).unwrap();
    }

    #[test]
    fn concurrent_workers_claim_a_scheduled_retry_only_once() {
        let database_path =
            std::env::temp_dir().join(format!("roktan-retry-concurrency-{}.sqlite", Id::new()));
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Concurrent snapshot".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            2,
        )
        .unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            3,
            "test",
            json!({}),
        )
        .unwrap();
        let run = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            now_unix_ms().unwrap().saturating_sub(20),
        )
        .with_action_snapshot(Some(action));

        {
            let store = SqliteStore::open(&database_path).unwrap();
            WorkspaceRepository::insert(&store, &workspace).unwrap();
            AutomationRepository::insert(&store, &rule).unwrap();
            EventJournal::append(&store, &event).unwrap();
            assert!(AutomationRunRepository::claim(&store, &run).unwrap());
            let failed_at = now_unix_ms().unwrap();
            let schedule =
                AutomationRetrySchedule::new(run.id(), workspace.id(), failed_at, 2, failed_at)
                    .unwrap();
            AutomationRunRepository::finish_with_failure_and_schedule(
                &store,
                workspace.id(),
                rule.id(),
                event.id(),
                failed_at,
                "temporary failure before concurrent claim",
                AutomationFailureMetadata {
                    failure_code: Some("connection.timeout"),
                    retryable: Some(true),
                },
                Some(&schedule),
            )
            .unwrap();
        }

        let barrier = Arc::new(std::sync::Barrier::new(2));
        let workers = (0..2)
            .map(|_| {
                let path = database_path.clone();
                let barrier = Arc::clone(&barrier);
                let workspace_id = workspace.id();
                let run_id = run.id();
                thread::spawn(move || {
                    let store = SqliteStore::open(path).unwrap();
                    barrier.wait();
                    AutomationRunRepository::start_scheduled_retry(
                        &store,
                        workspace_id,
                        run_id,
                        Id::new(),
                        2,
                        i64::MAX,
                    )
                    .unwrap()
                })
            })
            .collect::<Vec<_>>();
        let results = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>();

        assert_eq!(results.iter().filter(|result| result.is_some()).count(), 1);
        assert_eq!(results.iter().filter(|result| result.is_none()).count(), 1);

        let reopened_store = SqliteStore::open(&database_path).unwrap();
        let attempts =
            AutomationRunRepository::list_attempts(&reopened_store, workspace.id(), run.id())
                .unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Running);
        assert!(AutomationRetryScheduleRepository::list_due(
            &reopened_store,
            workspace.id(),
            i64::MAX,
            10,
        )
        .unwrap()
        .is_empty());

        drop(reopened_store);
        std::fs::remove_file(database_path).unwrap();
    }

    #[test]
    fn host_requires_an_existing_workspace() {
        let store = Arc::new(SqliteStore::in_memory().unwrap());
        let result = RoktanHost::new(store, Id::new(), config());
        assert!(matches!(result, Err(HostError::WorkspaceNotFound(_))));
    }

    #[test]
    fn host_registers_obs_without_connecting_until_started() {
        let store = Arc::new(SqliteStore::in_memory().unwrap());
        let workspace = Workspace::new(Id::new(), "Studio", 1).unwrap();
        WorkspaceRepository::insert(store.as_ref(), &workspace).unwrap();

        let host = RoktanHost::new(store, workspace.id(), config()).unwrap();

        let snapshot = host.obs_snapshot().unwrap();
        assert_eq!(snapshot.state, IntegrationState::Stopped);
        assert_eq!(
            snapshot
                .capabilities
                .iter()
                .map(Capability::as_str)
                .collect::<Vec<_>>(),
            vec!["scene.list.read", "scene.switch"]
        );
    }
}
