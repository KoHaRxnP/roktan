use roktan_core::Id;
use roktan_domain::{AutomationAction, RetrySafety};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Durable lifecycle state for one rule/event pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationRunStatus {
    Running,
    Succeeded,
    Failed,
    Interrupted,
}

impl AutomationRunStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AutomationRunRepositoryError> {
        match value {
            "running" => Ok(Self::Running),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "interrupted" => Ok(Self::Interrupted),
            _ => Err(AutomationRunRepositoryError::new(
                "unknown automation run status",
            )),
        }
    }
}

/// Guidance for recovering a run without silently repeating an unsafe side effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationRecoveryRecommendation {
    NotInterrupted,
    RetryMayBeSafe,
    DoNotRetryAutomatically,
    RequiresManualReview,
}

/// A durable record of one automation rule handling one triggering event.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRun {
    id: Id,
    workspace_id: Id,
    rule_id: Id,
    event_id: Id,
    rule_name: String,
    event_type: String,
    action_snapshot: Option<AutomationAction>,
    status: AutomationRunStatus,
    started_at_unix_ms: i64,
    finished_at_unix_ms: Option<i64>,
    error: Option<String>,
}

impl AutomationRun {
    #[must_use]
    pub fn started(
        id: Id,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        rule_name: impl Into<String>,
        event_type: impl Into<String>,
        started_at_unix_ms: i64,
    ) -> Self {
        Self {
            id,
            workspace_id,
            rule_id,
            event_id,
            rule_name: rule_name.into(),
            event_type: event_type.into(),
            action_snapshot: None,
            status: AutomationRunStatus::Running,
            started_at_unix_ms,
            finished_at_unix_ms: None,
            error: None,
        }
    }

    #[must_use]
    pub fn with_action_snapshot(mut self, action: Option<AutomationAction>) -> Self {
        self.action_snapshot = action;
        self
    }

    #[must_use]
    pub fn action_snapshot(&self) -> Option<&AutomationAction> {
        self.action_snapshot.as_ref()
    }

    #[must_use]
    pub fn with_persisted_state(
        mut self,
        status: AutomationRunStatus,
        finished_at_unix_ms: Option<i64>,
        error: Option<String>,
    ) -> Self {
        self.status = status;
        self.finished_at_unix_ms = finished_at_unix_ms;
        self.error = error;
        self
    }

    #[must_use]
    pub fn id(&self) -> Id {
        self.id
    }
    #[must_use]
    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }
    #[must_use]
    pub fn rule_id(&self) -> Id {
        self.rule_id
    }
    #[must_use]
    pub fn event_id(&self) -> Id {
        self.event_id
    }
    #[must_use]
    pub fn rule_name(&self) -> &str {
        &self.rule_name
    }
    #[must_use]
    pub fn event_type(&self) -> &str {
        &self.event_type
    }
    #[must_use]
    pub fn status(&self) -> AutomationRunStatus {
        self.status
    }
    /// Evaluates recovery guidance using the action's declared retry contract.
    /// This does not execute a retry or override the durable run claim.
    #[must_use]
    pub fn recovery_recommendation(
        &self,
        retry_safety: RetrySafety,
    ) -> AutomationRecoveryRecommendation {
        if self.status != AutomationRunStatus::Interrupted {
            return AutomationRecoveryRecommendation::NotInterrupted;
        }

        match retry_safety {
            RetrySafety::Idempotent => AutomationRecoveryRecommendation::RetryMayBeSafe,
            RetrySafety::AtMostOnce => AutomationRecoveryRecommendation::DoNotRetryAutomatically,
            RetrySafety::ManualOnly => AutomationRecoveryRecommendation::RequiresManualReview,
        }
    }

    pub fn started_at_unix_ms(&self) -> i64 {
        self.started_at_unix_ms
    }
    #[must_use]
    pub fn finished_at_unix_ms(&self) -> Option<i64> {
        self.finished_at_unix_ms
    }
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// A single durable attempt belonging to an automation run.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRunAttempt {
    id: Id,
    run_id: Id,
    workspace_id: Id,
    attempt_number: u32,
    status: AutomationRunStatus,
    started_at_unix_ms: i64,
    finished_at_unix_ms: Option<i64>,
    error: Option<String>,
    failure_code: Option<String>,
    retryable: Option<bool>,
}

impl AutomationRunAttempt {
    #[must_use]
    pub fn new(id: Id, run_id: Id, workspace_id: Id, attempt_number: u32) -> Self {
        Self {
            id,
            run_id,
            workspace_id,
            attempt_number,
            status: AutomationRunStatus::Running,
            started_at_unix_ms: 0,
            finished_at_unix_ms: None,
            error: None,
            failure_code: None,
            retryable: None,
        }
    }

    #[must_use]
    pub fn with_persisted_state(
        mut self,
        status: AutomationRunStatus,
        started_at_unix_ms: i64,
        finished_at_unix_ms: Option<i64>,
        error: Option<String>,
    ) -> Self {
        self.status = status;
        self.started_at_unix_ms = started_at_unix_ms;
        self.finished_at_unix_ms = finished_at_unix_ms;
        self.error = error;
        self
    }
    #[must_use]
    pub fn with_failure_metadata(
        mut self,
        failure_code: Option<String>,
        retryable: Option<bool>,
    ) -> Self {
        self.failure_code = failure_code;
        self.retryable = retryable;
        self
    }
    #[must_use]
    pub fn failure_code(&self) -> Option<&str> {
        self.failure_code.as_deref()
    }
    #[must_use]
    pub fn retryable(&self) -> Option<bool> {
        self.retryable
    }
    #[must_use]
    pub fn id(&self) -> Id {
        self.id
    }
    #[must_use]
    pub fn run_id(&self) -> Id {
        self.run_id
    }
    #[must_use]
    pub fn workspace_id(&self) -> Id {
        self.workspace_id
    }
    #[must_use]
    pub fn attempt_number(&self) -> u32 {
        self.attempt_number
    }
    #[must_use]
    pub fn status(&self) -> AutomationRunStatus {
        self.status
    }
    #[must_use]
    pub fn started_at_unix_ms(&self) -> i64 {
        self.started_at_unix_ms
    }
    #[must_use]
    pub fn finished_at_unix_ms(&self) -> Option<i64> {
        self.finished_at_unix_ms
    }
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Structured failure details supplied by an integration when an action fails.\n#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]\npub struct AutomationFailureMetadata<'a> {\n    pub failure_code: Option<&'a str>,\n    pub retryable: Option<bool>,\n}\n\n/// Persistence boundary for durable execution claims and history.\npub trait AutomationRunRepository: Send + Sync {
    /// Atomically claims a rule/event pair. Returns false if it was already claimed.
    fn claim(&self, run: &AutomationRun) -> Result<bool, AutomationRunRepositoryError>;
    /// Marks every still-running run in a workspace as interrupted during startup.
    /// The external side effect may or may not have happened; callers must not retry blindly.
    fn interrupt_running(
        &self,
        workspace_id: Id,
        interrupted_at_unix_ms: i64,
    ) -> Result<usize, AutomationRunRepositoryError>;
    fn finish(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        status: AutomationRunStatus,
        finished_at_unix_ms: i64,
        error: Option<&str>,
    ) -> Result<(), AutomationRunRepositoryError>;
    /// Persists structured failure metadata for the latest attempt.
    fn finish_with_failure(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        finished_at_unix_ms: i64,
        error: &str,
        metadata: AutomationFailureMetadata<'_>,
    ) -> Result<(), AutomationRunRepositoryError> {
        let _ = metadata;
        self.finish(
            workspace_id,
            rule_id,
            event_id,
            AutomationRunStatus::Failed,
            finished_at_unix_ms,
            Some(error),
        )
    }
    fn list(
        &self,
        workspace_id: Id,
        limit: usize,
    ) -> Result<Vec<AutomationRun>, AutomationRunRepositoryError>;
    /// Returns attempts for a run, scoped to its workspace and ordered by attempt number.
    fn list_attempts(
        &self,
        workspace_id: Id,
        run_id: Id,
    ) -> Result<Vec<AutomationRunAttempt>, AutomationRunRepositoryError>;
    fn retry_interrupted(
        &self,
        workspace_id: Id,
        run_id: Id,
        attempt_id: Id,
        started_at_unix_ms: i64,
    ) -> Result<Option<AutomationAction>, AutomationRunRepositoryError>;
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{message}")]
pub struct AutomationRunRepositoryError {
    message: String,
}

impl AutomationRunRepositoryError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    fn interrupted_run() -> AutomationRun {
        AutomationRun::started(
            Id::new(),
            Id::new(),
            Id::new(),
            Id::new(),
            "Rule",
            "stream.started",
            10,
        )
        .with_persisted_state(
            AutomationRunStatus::Interrupted,
            Some(20),
            Some("outcome unknown".into()),
        )
    }

    #[test]
    fn recommends_recovery_from_interrupted_status_and_action_contract() {
        let run = interrupted_run();
        assert_eq!(
            run.recovery_recommendation(RetrySafety::Idempotent),
            AutomationRecoveryRecommendation::RetryMayBeSafe
        );
        assert_eq!(
            run.recovery_recommendation(RetrySafety::AtMostOnce),
            AutomationRecoveryRecommendation::DoNotRetryAutomatically
        );
        assert_eq!(
            run.recovery_recommendation(RetrySafety::ManualOnly),
            AutomationRecoveryRecommendation::RequiresManualReview
        );
    }

    #[test]
    fn completed_runs_are_not_recommended_for_recovery() {
        let run = AutomationRun::started(
            Id::new(),
            Id::new(),
            Id::new(),
            Id::new(),
            "Rule",
            "stream.started",
            10,
        )
        .with_persisted_state(AutomationRunStatus::Succeeded, Some(20), None);
        assert_eq!(
            run.recovery_recommendation(RetrySafety::Idempotent),
            AutomationRecoveryRecommendation::NotInterrupted
        );
    }
}
