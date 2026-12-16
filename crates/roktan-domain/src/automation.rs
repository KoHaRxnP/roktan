use roktan_core::Id;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A deliberately small, typed action set. New actions require explicit capability
/// mapping in the host rather than accepting arbitrary integration commands.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutomationAction {
    SwitchObsScene { scene_name: String },
}

/// Describes whether an action can be safely repeated after an uncertain outcome.
/// This is a semantic contract; it does not itself schedule retries.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetrySafety {
    /// Repeating the action converges on the same desired state.
    Idempotent,
    /// The action must not be repeated automatically because it may duplicate an effect.
    AtMostOnce,
    /// The outcome requires an explicit operator decision before another attempt.
    ManualOnly,
}

impl AutomationAction {
    /// Returns the retry contract for this action type.
    #[must_use]
    pub const fn retry_safety(&self) -> RetrySafety {
        match self {
            // Setting the program scene to a named target is a state-setting operation.
            // Repeating it converges on the same scene, unlike sending a notification.
            Self::SwitchObsScene { .. } => RetrySafety::Idempotent,
        }
    }

    fn validate(&self) -> Result<(), AutomationRuleError> {
        match self {
            Self::SwitchObsScene { scene_name } => {
                let name = scene_name.trim();
                if name.is_empty() || name.len() > 100 {
                    return Err(AutomationRuleError::InvalidAction);
                }
            }
        }
        Ok(())
    }
}

/// A workspace-scoped event trigger and one explicitly typed action.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRule {
    id: Id,
    workspace_id: Id,
    name: String,
    event_type: String,
    action: AutomationAction,
    enabled: bool,
    created_at_unix_ms: i64,
    updated_at_unix_ms: i64,
}

impl AutomationRule {
    pub fn new(
        id: Id,
        workspace_id: Id,
        name: impl Into<String>,
        event_type: impl Into<String>,
        action: AutomationAction,
        enabled: bool,
        created_at_unix_ms: i64,
    ) -> Result<Self, AutomationRuleError> {
        let name = name.into().trim().to_owned();
        let event_type = event_type.into().trim().to_ascii_lowercase();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(AutomationRuleError::InvalidName);
        }
        if event_type.is_empty()
            || event_type.len() > 200
            || !event_type.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || byte == b'.'
                    || byte == b'_'
                    || byte == b'-'
            })
        {
            return Err(AutomationRuleError::InvalidEventType);
        }
        if created_at_unix_ms < 0 {
            return Err(AutomationRuleError::InvalidTimestamp);
        }
        if event_type == "obs.scene.program_changed"
            && matches!(action, AutomationAction::SwitchObsScene { .. })
        {
            return Err(AutomationRuleError::ActionWouldCreateEventLoop);
        }
        action.validate()?;

        Ok(Self {
            id,
            workspace_id,
            name,
            event_type,
            action,
            enabled,
            created_at_unix_ms,
            updated_at_unix_ms: created_at_unix_ms,
        })
    }

    pub fn set_enabled(
        &mut self,
        enabled: bool,
        updated_at_unix_ms: i64,
    ) -> Result<(), AutomationRuleError> {
        if updated_at_unix_ms < self.updated_at_unix_ms {
            return Err(AutomationRuleError::InvalidTimestamp);
        }
        self.enabled = enabled;
        self.updated_at_unix_ms = updated_at_unix_ms;
        Ok(())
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
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn event_type(&self) -> &str {
        &self.event_type
    }

    #[must_use]
    pub fn action(&self) -> &AutomationAction {
        &self.action
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    #[must_use]
    pub fn created_at_unix_ms(&self) -> i64 {
        self.created_at_unix_ms
    }

    #[must_use]
    pub fn updated_at_unix_ms(&self) -> i64 {
        self.updated_at_unix_ms
    }

    #[must_use]
    pub fn matches(&self, event_type: &str) -> bool {
        self.enabled && self.event_type == event_type
    }
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum AutomationRuleError {
    #[error("automation rule name must contain between 1 and 100 characters")]
    InvalidName,
    #[error("automation event type must be a valid identifier")]
    InvalidEventType,
    #[error("automation action configuration is invalid")]
    InvalidAction,
    #[error("switching the program scene cannot be triggered by a program-scene change")]
    ActionWouldCreateEventLoop,
    #[error("automation timestamp is invalid or moves backwards")]
    InvalidTimestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_scene_switch_as_idempotent() {
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Live".into(),
        };
        assert_eq!(action.retry_safety(), RetrySafety::Idempotent);
    }

    #[test]
    fn normalizes_trigger_and_matches_only_enabled_exact_event_type() {
        let mut rule = AutomationRule::new(
            Id::new(),
            Id::new(),
            " Switch scene ",
            " STREAM.STARTED ",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            10,
        )
        .unwrap();
        assert_eq!(rule.event_type(), "stream.started");
        assert!(rule.matches("stream.started"));
        assert!(!rule.matches("stream.ended"));
        rule.set_enabled(false, 11).unwrap();
        assert!(!rule.matches("stream.started"));
    }

    #[test]
    fn rejects_direct_scene_switch_event_loop() {
        assert_eq!(
            AutomationRule::new(
                Id::new(),
                Id::new(),
                "Loop",
                "obs.scene.program_changed",
                AutomationAction::SwitchObsScene {
                    scene_name: "Live".into(),
                },
                true,
                1,
            )
            .unwrap_err(),
            AutomationRuleError::ActionWouldCreateEventLoop
        );
    }

    #[test]
    fn rejects_invalid_scene_action() {
        assert_eq!(
            AutomationRule::new(
                Id::new(),
                Id::new(),
                "Rule",
                "stream.started",
                AutomationAction::SwitchObsScene {
                    scene_name: " ".into(),
                },
                true,
                1,
            )
            .unwrap_err(),
            AutomationRuleError::InvalidAction
        );
    }
}
