use crate::AutomationRetrySchedule;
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

/// Bounded exponential retry policy for failed automation attempts.
///
/// A retry requires an explicit retryable integration failure and an idempotent
/// action snapshot. The attempt limit includes the initial execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRetryPolicy {
    max_attempts: u32,
    initial_delay_ms: u64,
    max_delay_ms: u64,
}

impl AutomationRetryPolicy {
    pub fn new(
        max_attempts: u32,
        initial_delay_ms: u64,
        max_delay_ms: u64,
    ) -> Result<Self, AutomationRetryPolicyError> {
        if max_attempts == 0 || initial_delay_ms == 0 || max_delay_ms < initial_delay_ms {
            return Err(AutomationRetryPolicyError::InvalidConfiguration);
        }
        Ok(Self {
            max_attempts,
            initial_delay_ms,
            max_delay_ms,
        })
    }

    #[must_use]
    pub fn max_attempts(self) -> u32 {
        self.max_attempts
    }

    /// Returns the next due timestamp using the action's domain-level retry contract.
    pub fn next_retry_at(
        self,
        action: &AutomationAction,
        integration_retryable: Option<bool>,
        completed_attempts: u32,
        failed_at_unix_ms: i64,
    ) -> Result<Option<i64>, AutomationRetryPolicyError> {
        self.next_retry_at_with_safety(
            action.retry_safety(),
            integration_retryable,
            completed_attempts,
            failed_at_unix_ms,
        )
    }

    /// Returns the next due timestamp using the discovered integration action contract.
    pub fn next_retry_at_with_safety(
        self,
        retry_safety: RetrySafety,
        integration_retryable: Option<bool>,
        completed_attempts: u32,
        failed_at_unix_ms: i64,
    ) -> Result<Option<i64>, AutomationRetryPolicyError> {
        if failed_at_unix_ms < 0 {
            return Err(AutomationRetryPolicyError::InvalidTimestamp);
        }
        if integration_retryable != Some(true)
            || retry_safety != RetrySafety::Idempotent
            || completed_attempts == 0
            || completed_attempts >= self.max_attempts
        {
            return Ok(None);
        }
        let exponent = completed_attempts.saturating_sub(1).min(63);
        let multiplier = 1_u64 << exponent;
        let delay = self
            .initial_delay_ms
            .saturating_mul(multiplier)
            .min(self.max_delay_ms);
        let delay =
            i64::try_from(delay).map_err(|_| AutomationRetryPolicyError::TimestampOverflow)?;
        let due_at = failed_at_unix_ms
            .checked_add(delay)
            .ok_or(AutomationRetryPolicyError::TimestampOverflow)?;
        Ok(Some(due_at))
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum AutomationRetryPolicyError {
    #[error("retry policy configuration is invalid")]
    InvalidConfiguration,
    #[error("retry timestamp cannot be negative")]
    InvalidTimestamp,
    #[error("retry timestamp overflowed")]
    TimestampOverflow,
}

/// Structured failure details supplied by an integration when an action fails.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AutomationFailureMetadata<'a> {
    pub failure_code: Option<&'a str>,
    pub retryable: Option<bool>,
}

/// Persistence boundary for durable execution claims and history.
pub trait AutomationRunRepository: Send + Sync {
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
    /// Atomically records a failed attempt and, when eligible, its next retry schedule.
    // Keep the atomic failure/schedule operation explicit; its parameters map directly to persisted fields.
    #[allow(clippy::too_many_arguments)]
    fn finish_with_failure_and_schedule(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        finished_at_unix_ms: i64,
        error: &str,
        metadata: AutomationFailureMetadata<'_>,
        schedule: Option<&AutomationRetrySchedule>,
    ) -> Result<(), AutomationRunRepositoryError>;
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

    /// Atomically consumes a due retry schedule and creates its next attempt.
    /// A missing, early, stale, or mismatched schedule is a no-op.
    fn start_scheduled_retry(
        &self,
        workspace_id: Id,
        run_id: Id,
        attempt_id: Id,
        expected_attempt_number: u32,
        now_unix_ms: i64,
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
    fn retry_policy_requires_explicit_integration_and_action_safety() {
        let policy = AutomationRetryPolicy::new(4, 1_000, 10_000).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Starting".into(),
        };
        assert_eq!(
            policy
                .next_retry_at(&action, Some(true), 1, 10_000)
                .unwrap(),
            Some(11_000)
        );
        assert_eq!(
            policy.next_retry_at(&action, None, 1, 10_000).unwrap(),
            None
        );
        assert_eq!(
            policy
                .next_retry_at(&action, Some(false), 1, 10_000)
                .unwrap(),
            None
        );
        assert_eq!(
            policy
                .next_retry_at(&action, Some(true), 4, 10_000)
                .unwrap(),
            None
        );
    }

    #[test]
    fn retry_policy_uses_discovered_retry_safety_and_fails_closed() {
        let policy = AutomationRetryPolicy::new(4, 1_000, 10_000).unwrap();
        assert_eq!(
            policy
                .next_retry_at_with_safety(RetrySafety::Idempotent, Some(true), 1, 10_000)
                .unwrap(),
            Some(11_000)
        );
        assert_eq!(
            policy
                .next_retry_at_with_safety(RetrySafety::AtMostOnce, Some(true), 1, 10_000)
                .unwrap(),
            None
        );
        assert_eq!(
            policy
                .next_retry_at_with_safety(RetrySafety::ManualOnly, Some(true), 1, 10_000)
                .unwrap(),
            None
        );
        assert_eq!(
            policy
                .next_retry_at_with_safety(RetrySafety::Idempotent, None, 1, 10_000)
                .unwrap(),
            None
        );
    }

    #[test]
    fn retry_policy_uses_capped_exponential_backoff() {
        let policy = AutomationRetryPolicy::new(6, 1_000, 3_000).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Starting".into(),
        };
        assert_eq!(
            policy.next_retry_at(&action, Some(true), 1, 5_000).unwrap(),
            Some(6_000)
        );
        assert_eq!(
            policy.next_retry_at(&action, Some(true), 2, 5_000).unwrap(),
            Some(7_000)
        );
        assert_eq!(
            policy.next_retry_at(&action, Some(true), 3, 5_000).unwrap(),
            Some(8_000)
        );
        assert_eq!(
            policy.next_retry_at(&action, Some(true), 4, 5_000).unwrap(),
            Some(8_000)
        );
    }

    #[test]
    fn retry_policy_rejects_invalid_configuration_and_timestamps() {
        assert_eq!(
            AutomationRetryPolicy::new(0, 1_000, 1_000),
            Err(AutomationRetryPolicyError::InvalidConfiguration)
        );
        assert_eq!(
            AutomationRetryPolicy::new(3, 2_000, 1_000),
            Err(AutomationRetryPolicyError::InvalidConfiguration)
        );
        let policy = AutomationRetryPolicy::new(3, 1_000, 2_000).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Starting".into(),
        };
        assert_eq!(
            policy.next_retry_at(&action, Some(true), 1, -1),
            Err(AutomationRetryPolicyError::InvalidTimestamp)
        );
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
