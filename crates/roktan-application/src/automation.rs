use roktan_core::Id;
use roktan_domain::{AutomationAction, AutomationRule, AutomationRuleError};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Persistence port for workspace-scoped automation rules.
pub trait AutomationRepository: Send + Sync {
    fn insert(&self, rule: &AutomationRule) -> Result<(), AutomationRepositoryError>;
    fn list(&self, workspace_id: Id) -> Result<Vec<AutomationRule>, AutomationRepositoryError>;
    fn set_enabled(
        &self,
        workspace_id: Id,
        rule_id: Id,
        enabled: bool,
        updated_at_unix_ms: i64,
    ) -> Result<Option<AutomationRule>, AutomationRepositoryError>;
}

impl<T> AutomationRepository for &T
where
    T: AutomationRepository + ?Sized,
{
    fn insert(&self, rule: &AutomationRule) -> Result<(), AutomationRepositoryError> {
        (**self).insert(rule)
    }

    fn list(&self, workspace_id: Id) -> Result<Vec<AutomationRule>, AutomationRepositoryError> {
        (**self).list(workspace_id)
    }

    fn set_enabled(
        &self,
        workspace_id: Id,
        rule_id: Id,
        enabled: bool,
        updated_at_unix_ms: i64,
    ) -> Result<Option<AutomationRule>, AutomationRepositoryError> {
        (**self).set_enabled(workspace_id, rule_id, enabled, updated_at_unix_ms)
    }
}

pub struct CreateAutomationRule<R> {
    repository: R,
}

impl<R> CreateAutomationRule<R>
where
    R: AutomationRepository,
{
    #[must_use]
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn execute(
        &self,
        workspace_id: Id,
        name: impl Into<String>,
        event_type: impl Into<String>,
        action: AutomationAction,
    ) -> Result<AutomationRule, AutomationUseCaseError> {
        let now = now_unix_ms()?;
        let rule = AutomationRule::new(
            Id::new(),
            workspace_id,
            name,
            event_type,
            action,
            true,
            now,
        )?;
        self.repository.insert(&rule)?;
        Ok(rule)
    }
}

pub struct ListAutomationRules<R> {
    repository: R,
}

impl<R> ListAutomationRules<R>
where
    R: AutomationRepository,
{
    #[must_use]
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn execute(
        &self,
        workspace_id: Id,
    ) -> Result<Vec<AutomationRule>, AutomationUseCaseError> {
        Ok(self.repository.list(workspace_id)?)
    }
}

pub struct SetAutomationEnabled<R> {
    repository: R,
}

impl<R> SetAutomationEnabled<R>
where
    R: AutomationRepository,
{
    #[must_use]
    pub fn new(repository: R) -> Self {
        Self { repository }
    }

    pub fn execute(
        &self,
        workspace_id: Id,
        rule_id: Id,
        enabled: bool,
    ) -> Result<Option<AutomationRule>, AutomationUseCaseError> {
        Ok(self.repository.set_enabled(
            workspace_id,
            rule_id,
            enabled,
            now_unix_ms()?,
        )?)
    }
}

fn now_unix_ms() -> Result<i64, AutomationUseCaseError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| AutomationUseCaseError::Clock)?
        .as_millis()
        .try_into()
        .map_err(|_| AutomationUseCaseError::Clock)
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("{message}")]
pub struct AutomationRepositoryError {
    message: String,
}

impl AutomationRepositoryError {
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[derive(Debug, Error)]
pub enum AutomationUseCaseError {
    #[error(transparent)]
    Rule(#[from] AutomationRuleError),
    #[error(transparent)]
    Repository(#[from] AutomationRepositoryError),
    #[error("system clock is invalid or timestamp overflowed")]
    Clock,
}
