//! Creator-focused domain entities and their invariants.

mod automation;
mod workspace;

pub use automation::{AutomationAction, AutomationRule, AutomationRuleError, RetrySafety};
pub use workspace::{Workspace, WorkspaceError};
