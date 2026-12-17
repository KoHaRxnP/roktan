use roktan_application::{
    AutomationCheckpointError, AutomationCheckpointRepository, AutomationFailureMetadata,
    AutomationRepository, AutomationRepositoryError, AutomationRetrySchedule,
    AutomationRetryScheduleError, AutomationRetryScheduleRepository, AutomationRun,
    AutomationRunAttempt, AutomationRunRepository, AutomationRunRepositoryError,
    AutomationRunStatus, EventJournal, EventJournalEntry, WorkspaceRepository,
    WorkspaceRepositoryError,
};
use roktan_core::Id;
use roktan_domain::{AutomationAction, AutomationRule, Workspace};
use roktan_events::EventEnvelope;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;
use std::{sync::Mutex, time::Duration};

const INITIAL_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 100),
    created_at_unix_ms INTEGER NOT NULL CHECK(created_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK(updated_at_unix_ms >= 0)
);

CREATE TABLE IF NOT EXISTS event_journal (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    event_type TEXT NOT NULL,
    schema_version INTEGER NOT NULL CHECK(schema_version > 0),
    occurred_at_unix_ms INTEGER NOT NULL CHECK(occurred_at_unix_ms >= 0),
    source TEXT NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_event_journal_workspace_sequence
    ON event_journal(workspace_id, sequence);

CREATE TABLE IF NOT EXISTS automation_rules (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 100),
    event_type TEXT NOT NULL,
    action_json TEXT NOT NULL,
    enabled INTEGER NOT NULL CHECK(enabled IN (0, 1)),
    created_at_unix_ms INTEGER NOT NULL CHECK(created_at_unix_ms >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK(updated_at_unix_ms >= created_at_unix_ms)
);

CREATE INDEX IF NOT EXISTS idx_automation_rules_workspace_enabled
    ON automation_rules(workspace_id, enabled, created_at_unix_ms);

CREATE TABLE IF NOT EXISTS automation_runs (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    rule_id TEXT NOT NULL REFERENCES automation_rules(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL REFERENCES event_journal(id) ON DELETE CASCADE,
    rule_name TEXT NOT NULL,
    event_type TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('running', 'succeeded', 'failed', 'interrupted')),
    started_at_unix_ms INTEGER NOT NULL CHECK(started_at_unix_ms >= 0),
    finished_at_unix_ms INTEGER,
    error TEXT,
    UNIQUE(workspace_id, rule_id, event_id),
    CHECK((status = 'running' AND finished_at_unix_ms IS NULL)
       OR (status IN ('succeeded', 'failed', 'interrupted') AND finished_at_unix_ms IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS idx_automation_runs_workspace_started
    ON automation_runs(workspace_id, started_at_unix_ms DESC);

CREATE TABLE IF NOT EXISTS automation_run_actions (
    run_id TEXT PRIMARY KEY NOT NULL REFERENCES automation_runs(id) ON DELETE CASCADE,
    action_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS automation_run_attempts (
    id TEXT PRIMARY KEY NOT NULL,
    run_id TEXT NOT NULL REFERENCES automation_runs(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    attempt_number INTEGER NOT NULL CHECK(attempt_number >= 1),
    status TEXT NOT NULL CHECK(status IN ('running', 'succeeded', 'failed', 'interrupted')),
    started_at_unix_ms INTEGER NOT NULL CHECK(started_at_unix_ms >= 0),
    finished_at_unix_ms INTEGER,
    error TEXT,
    failure_code TEXT,
    retryable INTEGER CHECK(retryable IN (0, 1)),
    UNIQUE(run_id, attempt_number),
    CHECK((status = 'running' AND finished_at_unix_ms IS NULL)
       OR (status IN ('succeeded', 'failed', 'interrupted') AND finished_at_unix_ms IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS idx_automation_attempts_workspace_started
    ON automation_run_attempts(workspace_id, started_at_unix_ms DESC);

CREATE TRIGGER IF NOT EXISTS automation_run_create_first_attempt
AFTER INSERT ON automation_runs
BEGIN
    INSERT OR IGNORE INTO automation_run_attempts
        (id, run_id, workspace_id, attempt_number, status,
         started_at_unix_ms, finished_at_unix_ms, error)
    VALUES (
        NEW.id, NEW.id, NEW.workspace_id, 1, NEW.status,
        NEW.started_at_unix_ms, NEW.finished_at_unix_ms, NEW.error
    );
END;

CREATE TRIGGER IF NOT EXISTS automation_run_sync_attempt_status
AFTER UPDATE OF status, finished_at_unix_ms, error ON automation_runs
BEGIN
    UPDATE automation_run_attempts
    SET status = NEW.status,
        finished_at_unix_ms = NEW.finished_at_unix_ms,
        error = NEW.error
    WHERE run_id = NEW.id
      AND status = 'running';
END;

CREATE TABLE IF NOT EXISTS automation_retry_schedules (
    run_id TEXT PRIMARY KEY NOT NULL REFERENCES automation_runs(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    due_at_unix_ms INTEGER NOT NULL CHECK(due_at_unix_ms >= 0),
    next_attempt_number INTEGER NOT NULL CHECK(next_attempt_number >= 2),
    created_at_unix_ms INTEGER NOT NULL CHECK(created_at_unix_ms >= 0)
);

CREATE INDEX IF NOT EXISTS idx_automation_retry_due
    ON automation_retry_schedules(workspace_id, due_at_unix_ms);

CREATE TABLE IF NOT EXISTS automation_checkpoints (
    workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    last_sequence INTEGER NOT NULL CHECK(last_sequence >= 0),
    updated_at_unix_ms INTEGER NOT NULL CHECK(updated_at_unix_ms >= 0)
);
";

/// A SQLite-backed local store. A mutex serializes access to its connection.
pub struct SqliteStore {
    connection: Mutex<Connection>,
}

impl SqliteStore {
    /// Opens or creates a database at the supplied path and applies migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SqliteStoreError> {
        let connection = Connection::open(path)?;
        Self::from_connection(connection)
    }

    /// Creates an isolated in-memory store, useful for tests and ephemeral sessions.
    pub fn in_memory() -> Result<Self, SqliteStoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self, SqliteStoreError> {
        // Let concurrent worker connections wait briefly for an active writer
        // instead of failing immediately with SQLITE_BUSY.
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        connection.execute_batch(INITIAL_SCHEMA)?;
        let attempt_columns = {
            let mut statement = connection.prepare("PRAGMA table_info(automation_run_attempts)")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        if !attempt_columns
            .iter()
            .any(|column| column == "failure_code")
        {
            connection.execute(
                "ALTER TABLE automation_run_attempts ADD COLUMN failure_code TEXT",
                [],
            )?;
        }
        if !attempt_columns.iter().any(|column| column == "retryable") {
            connection.execute(
                "ALTER TABLE automation_run_attempts ADD COLUMN retryable INTEGER CHECK(retryable IN (0, 1))",
                [],
            )?;
        }
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS schema_migrations (
                 version INTEGER PRIMARY KEY NOT NULL,
                 applied_at_unix_ms INTEGER NOT NULL CHECK(applied_at_unix_ms >= 0)
             );
             INSERT OR IGNORE INTO automation_run_attempts
                 (id, run_id, workspace_id, attempt_number, status,
                  started_at_unix_ms, finished_at_unix_ms, error)
             SELECT id, id, workspace_id, 1, status,
                    started_at_unix_ms, finished_at_unix_ms, error
             FROM automation_runs;
             UPDATE automation_run_attempts
             SET id = run_id
             WHERE id LIKE '%:attempt:%';
             INSERT OR IGNORE INTO schema_migrations(version, applied_at_unix_ms)
             VALUES (1, 0);
             INSERT OR IGNORE INTO schema_migrations(version, applied_at_unix_ms)
             VALUES (2, 0);
             COMMIT;",
        )?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }
}

impl WorkspaceRepository for SqliteStore {
    fn insert(&self, workspace: &Workspace) -> Result<(), WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        connection
            .execute(
                "INSERT INTO workspaces (id, name, created_at_unix_ms, updated_at_unix_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    workspace.id().to_string(),
                    workspace.name(),
                    workspace.created_at_unix_ms(),
                    workspace.updated_at_unix_ms()
                ],
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn get(&self, id: Id) -> Result<Option<Workspace>, WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let row = connection
            .query_row(
                "SELECT id, name, created_at_unix_ms FROM workspaces WHERE id = ?1",
                [id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        row.map(|(id, name, created_at)| {
            let id =
                Id::parse(&id).map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            Workspace::new(id, name, created_at)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))
        })
        .transpose()
    }

    fn list(&self) -> Result<Vec<Workspace>, WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, created_at_unix_ms FROM workspaces
                 ORDER BY created_at_unix_ms ASC, id ASC",
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        rows.map(|row| {
            let (id, name, created_at) =
                row.map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let id =
                Id::parse(&id).map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            Workspace::new(id, name, created_at)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))
        })
        .collect()
    }
}

impl EventJournal for SqliteStore {
    fn append(&self, event: &EventEnvelope) -> Result<i64, WorkspaceRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let payload = serde_json::to_string(event.payload())
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        connection
            .execute(
                "INSERT OR IGNORE INTO event_journal
                 (id, workspace_id, event_type, schema_version, occurred_at_unix_ms, source, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    event.id().to_string(),
                    event.workspace_id().to_string(),
                    event.event_type(),
                    event.schema_version(),
                    event.occurred_at_unix_ms(),
                    event.source(),
                    payload,
                ],
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        let existing = connection
            .query_row(
                "SELECT sequence, workspace_id, event_type, schema_version,
                        occurred_at_unix_ms, source, payload_json
                 FROM event_journal WHERE id = ?1",
                [event.id().to_string()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, u16>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        let (
            sequence,
            workspace_id,
            event_type,
            schema_version,
            occurred_at,
            source,
            stored_payload,
        ) = existing;
        let matches = workspace_id == event.workspace_id().to_string()
            && event_type == event.event_type()
            && schema_version == event.schema_version()
            && occurred_at == event.occurred_at_unix_ms()
            && source == event.source()
            && stored_payload == payload;
        if !matches {
            return Err(WorkspaceRepositoryError::new(
                "event ID collision: an event with this ID already exists with different content",
            ));
        }

        Ok(sequence)
    }

    fn read_after(
        &self,
        workspace_id: Id,
        sequence: i64,
        limit: usize,
    ) -> Result<Vec<EventJournalEntry>, WorkspaceRepositoryError> {
        if sequence < 0 {
            return Err(WorkspaceRepositoryError::new(
                "event sequence must not be negative",
            ));
        }
        if limit == 0 || limit > 1_000 {
            return Err(WorkspaceRepositoryError::new(
                "event read limit must be between 1 and 1000",
            ));
        }

        let connection = self
            .connection
            .lock()
            .map_err(|_| WorkspaceRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT sequence, id, workspace_id, event_type, schema_version,
                        occurred_at_unix_ms, source, payload_json
                 FROM event_journal
                 WHERE workspace_id = ?1 AND sequence > ?2
                 ORDER BY sequence ASC
                 LIMIT ?3",
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        let rows = statement
            .query_map(
                params![workspace_id.to_string(), sequence, limit as i64],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, u16>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                },
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;

        rows.map(|row| {
            let (sequence, id, workspace_id, event_type, version, occurred_at, source, payload) =
                row.map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let id =
                Id::parse(&id).map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let workspace_id = Id::parse(&workspace_id)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let payload = serde_json::from_str(&payload)
                .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            let event = EventEnvelope::new(
                id,
                workspace_id,
                event_type,
                version,
                occurred_at,
                source,
                payload,
            )
            .map_err(|error| WorkspaceRepositoryError::new(error.to_string()))?;
            Ok(EventJournalEntry::new(sequence, event))
        })
        .collect()
    }
}

impl AutomationRepository for SqliteStore {
    fn insert(&self, rule: &AutomationRule) -> Result<(), AutomationRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRepositoryError::new("SQLite connection lock poisoned"))?;
        let action = serde_json::to_string(rule.action())
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        connection
            .execute(
                "INSERT INTO automation_rules
                 (id, workspace_id, name, event_type, action_json, enabled, created_at_unix_ms, updated_at_unix_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    rule.id().to_string(),
                    rule.workspace_id().to_string(),
                    rule.name(),
                    rule.event_type(),
                    action,
                    if rule.enabled() { 1_i64 } else { 0_i64 },
                    rule.created_at_unix_ms(),
                    rule.updated_at_unix_ms()
                ],
            )
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn list(&self, workspace_id: Id) -> Result<Vec<AutomationRule>, AutomationRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT id, workspace_id, name, event_type, action_json, enabled,
                        created_at_unix_ms, updated_at_unix_ms
                 FROM automation_rules WHERE workspace_id = ?1
                 ORDER BY created_at_unix_ms ASC, id ASC",
            )
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        let rows = statement
            .query_map([workspace_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                ))
            })
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;

        rows.map(|row| {
            let (id, workspace, name, event_type, action, enabled, created, updated) =
                row.map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
            let action: AutomationAction = serde_json::from_str(&action)
                .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
            let mut rule = AutomationRule::new(
                Id::parse(&id)
                    .map_err(|error| AutomationRepositoryError::new(error.to_string()))?,
                Id::parse(&workspace)
                    .map_err(|error| AutomationRepositoryError::new(error.to_string()))?,
                name,
                event_type,
                action,
                enabled,
                created,
            )
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
            rule.set_enabled(enabled, updated)
                .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
            Ok(rule)
        })
        .collect()
    }

    fn set_enabled(
        &self,
        workspace_id: Id,
        rule_id: Id,
        enabled: bool,
        updated_at_unix_ms: i64,
    ) -> Result<Option<AutomationRule>, AutomationRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRepositoryError::new("SQLite connection lock poisoned"))?;
        let current = connection
            .query_row(
                "SELECT id, workspace_id, name, event_type, action_json, enabled,
                        created_at_unix_ms, updated_at_unix_ms
                 FROM automation_rules WHERE workspace_id = ?1 AND id = ?2",
                params![workspace_id.to_string(), rule_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, bool>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        let Some((id, workspace, name, event_type, action, current_enabled, created, updated)) =
            current
        else {
            return Ok(None);
        };
        let action: AutomationAction = serde_json::from_str(&action)
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        let mut rule = AutomationRule::new(
            Id::parse(&id).map_err(|error| AutomationRepositoryError::new(error.to_string()))?,
            Id::parse(&workspace)
                .map_err(|error| AutomationRepositoryError::new(error.to_string()))?,
            name,
            event_type,
            action,
            current_enabled,
            created,
        )
        .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        rule.set_enabled(current_enabled, updated)
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        rule.set_enabled(enabled, updated_at_unix_ms)
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        connection
            .execute(
                "UPDATE automation_rules SET enabled = ?1, updated_at_unix_ms = ?2
                 WHERE workspace_id = ?3 AND id = ?4",
                params![
                    if enabled { 1_i64 } else { 0_i64 },
                    updated_at_unix_ms,
                    workspace_id.to_string(),
                    rule_id.to_string()
                ],
            )
            .map_err(|error| AutomationRepositoryError::new(error.to_string()))?;
        Ok(Some(rule))
    }
}

impl AutomationRetryScheduleRepository for SqliteStore {
    fn schedule(
        &self,
        schedule: &AutomationRetrySchedule,
    ) -> Result<(), AutomationRetryScheduleError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRetryScheduleError::new("SQLite connection lock poisoned"))?;
        connection
            .execute(
                "INSERT INTO automation_retry_schedules
                 (run_id, workspace_id, due_at_unix_ms, next_attempt_number, created_at_unix_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(run_id) DO UPDATE SET
                     due_at_unix_ms = excluded.due_at_unix_ms,
                     next_attempt_number = excluded.next_attempt_number,
                     created_at_unix_ms = excluded.created_at_unix_ms
                 WHERE automation_retry_schedules.workspace_id = excluded.workspace_id",
                rusqlite::params![
                    schedule.run_id().to_string(),
                    schedule.workspace_id().to_string(),
                    schedule.due_at_unix_ms(),
                    schedule.next_attempt_number(),
                    schedule.created_at_unix_ms()
                ],
            )
            .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?;
        Ok(())
    }

    fn list_due(
        &self,
        workspace_id: Id,
        now_unix_ms: i64,
        limit: usize,
    ) -> Result<Vec<AutomationRetrySchedule>, AutomationRetryScheduleError> {
        if now_unix_ms < 0 || !(1..=500).contains(&limit) {
            return Err(AutomationRetryScheduleError::new(
                "invalid retry schedule query",
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRetryScheduleError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT run_id, workspace_id, due_at_unix_ms, next_attempt_number, created_at_unix_ms
                 FROM automation_retry_schedules
                 WHERE workspace_id = ?1 AND due_at_unix_ms <= ?2
                 ORDER BY due_at_unix_ms, run_id LIMIT ?3",
            )
            .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?;
        let rows = statement
            .query_map(
                rusqlite::params![workspace_id.to_string(), now_unix_ms, limit as i64],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, u32>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?;
        let mut schedules = Vec::new();
        for row in rows {
            let (run_id, workspace_id, due_at, next_attempt, created_at) =
                row.map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?;
            schedules.push(AutomationRetrySchedule::new(
                Id::parse(&run_id)
                    .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?,
                Id::parse(&workspace_id)
                    .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?,
                due_at,
                next_attempt,
                created_at,
            )?);
        }
        Ok(schedules)
    }

    fn remove(&self, workspace_id: Id, run_id: Id) -> Result<bool, AutomationRetryScheduleError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRetryScheduleError::new("SQLite connection lock poisoned"))?;
        let changed = connection
            .execute(
                "DELETE FROM automation_retry_schedules WHERE workspace_id = ?1 AND run_id = ?2",
                rusqlite::params![workspace_id.to_string(), run_id.to_string()],
            )
            .map_err(|error| AutomationRetryScheduleError::new(error.to_string()))?;
        Ok(changed == 1)
    }
}

impl AutomationCheckpointRepository for SqliteStore {
    fn load(&self, workspace_id: Id) -> Result<i64, AutomationCheckpointError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationCheckpointError::new("SQLite connection lock poisoned"))?;
        connection
            .query_row(
                "SELECT last_sequence FROM automation_checkpoints WHERE workspace_id = ?1",
                [workspace_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map(|sequence| sequence.unwrap_or(0))
            .map_err(|error| AutomationCheckpointError::new(error.to_string()))
    }

    fn save(&self, workspace_id: Id, sequence: i64) -> Result<(), AutomationCheckpointError> {
        if sequence < 0 {
            return Err(AutomationCheckpointError::new(
                "automation checkpoint must not be negative",
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationCheckpointError::new("SQLite connection lock poisoned"))?;
        connection
            .execute(
                "INSERT INTO automation_checkpoints (workspace_id, last_sequence, updated_at_unix_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(workspace_id) DO UPDATE SET
                    last_sequence = MAX(automation_checkpoints.last_sequence, excluded.last_sequence),
                    updated_at_unix_ms = excluded.updated_at_unix_ms",
                params![workspace_id.to_string(), sequence, current_unix_ms()],
            )
            .map_err(|error| AutomationCheckpointError::new(error.to_string()))?;
        Ok(())
    }
}

fn current_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(i64::MAX)
}

impl AutomationRunRepository for SqliteStore {
    fn claim(&self, run: &AutomationRun) -> Result<bool, AutomationRunRepositoryError> {
        if run.started_at_unix_ms() < 0 {
            return Err(AutomationRunRepositoryError::new(
                "run timestamp must not be negative",
            ));
        }
        let action_json = run
            .action_snapshot()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let changed = transaction
            .execute(
                "INSERT OR IGNORE INTO automation_runs
                 (id, workspace_id, rule_id, event_id, rule_name, event_type, status,
                  started_at_unix_ms, finished_at_unix_ms, error)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7, NULL, NULL)",
                params![
                    run.id().to_string(),
                    run.workspace_id().to_string(),
                    run.rule_id().to_string(),
                    run.event_id().to_string(),
                    run.rule_name(),
                    run.event_type(),
                    run.started_at_unix_ms()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed == 1 {
            if let Some(action_json) = action_json {
                transaction
                    .execute(
                        "INSERT INTO automation_run_actions(run_id, action_json) VALUES (?1, ?2)",
                        params![run.id().to_string(), action_json],
                    )
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(changed == 1)
    }

    fn interrupt_running(
        &self,
        workspace_id: Id,
        interrupted_at_unix_ms: i64,
    ) -> Result<usize, AutomationRunRepositoryError> {
        if interrupted_at_unix_ms < 0 {
            return Err(AutomationRunRepositoryError::new(
                "interruption timestamp must not be negative",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = 'interrupted',
                     finished_at_unix_ms = MAX(started_at_unix_ms, ?1),
                     error = 'Application stopped before the outcome was recorded; the external action may or may not have completed.'
                 WHERE workspace_id = ?2 AND status = 'running'",
                params![interrupted_at_unix_ms, workspace_id.to_string()],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(changed)
    }

    fn finish(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        status: AutomationRunStatus,
        finished_at_unix_ms: i64,
        error: Option<&str>,
    ) -> Result<(), AutomationRunRepositoryError> {
        if status == AutomationRunStatus::Running || finished_at_unix_ms < 0 {
            return Err(AutomationRunRepositoryError::new(
                "invalid automation run completion",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let bounded_error = error.map(|value| value.chars().take(1000).collect::<String>());
        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = ?1, finished_at_unix_ms = ?2, error = ?3
                 WHERE workspace_id = ?4 AND rule_id = ?5 AND event_id = ?6 AND status = 'running'",
                params![
                    status.as_str(),
                    finished_at_unix_ms,
                    bounded_error,
                    workspace_id.to_string(),
                    rule_id.to_string(),
                    event_id.to_string()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "automation run claim was not found or already completed",
            ));
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn finish_with_failure(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        finished_at_unix_ms: i64,
        error: &str,
        metadata: AutomationFailureMetadata<'_>,
    ) -> Result<(), AutomationRunRepositoryError> {
        if finished_at_unix_ms < 0 {
            return Err(AutomationRunRepositoryError::new(
                "invalid automation run completion",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let bounded_error = error.chars().take(1000).collect::<String>();
        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = 'failed', finished_at_unix_ms = ?1, error = ?2
                 WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5 AND status = 'running'",
                params![
                    finished_at_unix_ms,
                    bounded_error,
                    workspace_id.to_string(),
                    rule_id.to_string(),
                    event_id.to_string()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "automation run claim was not found or already completed",
            ));
        }
        let metadata_changed = transaction
            .execute(
                "UPDATE automation_run_attempts
                 SET failure_code = ?1, retryable = ?2
                 WHERE workspace_id = ?3 AND run_id = (
                     SELECT id FROM automation_runs
                     WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5
                 ) AND attempt_number = (
                     SELECT MAX(attempt_number) FROM automation_run_attempts
                     WHERE run_id = (
                         SELECT id FROM automation_runs
                         WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5
                     )
                 )",
                params![
                    metadata.failure_code,
                    metadata
                        .retryable
                        .map(|value| if value { 1_i64 } else { 0_i64 }),
                    workspace_id.to_string(),
                    rule_id.to_string(),
                    event_id.to_string()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if metadata_changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "latest automation attempt was not found",
            ));
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn finish_with_failure_and_schedule(
        &self,
        workspace_id: Id,
        rule_id: Id,
        event_id: Id,
        finished_at_unix_ms: i64,
        error: &str,
        metadata: AutomationFailureMetadata<'_>,
        schedule: Option<&AutomationRetrySchedule>,
    ) -> Result<(), AutomationRunRepositoryError> {
        if finished_at_unix_ms < 0
            || schedule.is_some_and(|item| {
                item.workspace_id() != workspace_id
                    || item.created_at_unix_ms() != finished_at_unix_ms
            })
        {
            return Err(AutomationRunRepositoryError::new(
                "invalid automation failure or retry schedule",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let bounded_error = error.chars().take(1000).collect::<String>();
        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = 'failed', finished_at_unix_ms = ?1, error = ?2
                 WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5 AND status = 'running'",
                params![
                    finished_at_unix_ms,
                    bounded_error,
                    workspace_id.to_string(),
                    rule_id.to_string(),
                    event_id.to_string()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "automation run claim was not found or already completed",
            ));
        }
        let metadata_changed = transaction
            .execute(
                "UPDATE automation_run_attempts
                 SET failure_code = ?1, retryable = ?2
                 WHERE workspace_id = ?3 AND run_id = (
                     SELECT id FROM automation_runs
                     WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5
                 ) AND attempt_number = (
                     SELECT MAX(attempt_number) FROM automation_run_attempts
                     WHERE run_id = (
                         SELECT id FROM automation_runs
                         WHERE workspace_id = ?3 AND rule_id = ?4 AND event_id = ?5
                     )
                 )",
                params![
                    metadata.failure_code,
                    metadata
                        .retryable
                        .map(|value| if value { 1_i64 } else { 0_i64 }),
                    workspace_id.to_string(),
                    rule_id.to_string(),
                    event_id.to_string()
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if metadata_changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "latest automation attempt was not found",
            ));
        }
        if let Some(schedule) = schedule {
            let inserted = transaction
                .execute(
                    "INSERT INTO automation_retry_schedules
                     (run_id, workspace_id, due_at_unix_ms, next_attempt_number, created_at_unix_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(run_id) DO UPDATE SET
                         due_at_unix_ms = excluded.due_at_unix_ms,
                         next_attempt_number = excluded.next_attempt_number,
                         created_at_unix_ms = excluded.created_at_unix_ms
                     WHERE automation_retry_schedules.workspace_id = excluded.workspace_id",
                    params![
                        schedule.run_id().to_string(),
                        schedule.workspace_id().to_string(),
                        schedule.due_at_unix_ms(),
                        schedule.next_attempt_number(),
                        schedule.created_at_unix_ms()
                    ],
                )
                .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            if inserted != 1 {
                return Err(AutomationRunRepositoryError::new(
                    "retry schedule belongs to a different workspace",
                ));
            }
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(())
    }

    fn list(
        &self,
        workspace_id: Id,
        limit: usize,
    ) -> Result<Vec<AutomationRun>, AutomationRunRepositoryError> {
        if !(1..=500).contains(&limit) {
            return Err(AutomationRunRepositoryError::new(
                "automation run limit must be between 1 and 500",
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT runs.id, runs.workspace_id, runs.rule_id, runs.event_id, runs.rule_name, runs.event_type,
                        runs.status, runs.started_at_unix_ms, runs.finished_at_unix_ms, runs.error,
                        actions.action_json
                 FROM automation_runs AS runs
                 LEFT JOIN automation_run_actions AS actions ON actions.run_id = runs.id
                 WHERE runs.workspace_id = ?1
                 ORDER BY runs.started_at_unix_ms DESC, runs.id DESC LIMIT ?2",
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let rows = statement
            .query_map(params![workspace_id.to_string(), limit as i64], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, Option<i64>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            })
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        rows.map(|row| {
            let (
                id,
                workspace,
                rule,
                event,
                name,
                event_type,
                status,
                started,
                finished,
                error,
                action_json,
            ) = row.map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            let run = AutomationRun::started(
                Id::parse(&id)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                Id::parse(&workspace)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                Id::parse(&rule)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                Id::parse(&event)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                name,
                event_type,
                started,
            );
            let action = action_json
                .map(|json| serde_json::from_str(&json))
                .transpose()
                .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            Ok(run.with_action_snapshot(action).with_persisted_state(
                AutomationRunStatus::parse(&status)?,
                finished,
                error,
            ))
        })
        .collect()
    }

    fn list_attempts(
        &self,
        workspace_id: Id,
        run_id: Id,
    ) -> Result<Vec<AutomationRunAttempt>, AutomationRunRepositoryError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let mut statement = connection
            .prepare(
                "SELECT id, run_id, workspace_id, attempt_number, status,
                        started_at_unix_ms, finished_at_unix_ms, error, failure_code, retryable
                 FROM automation_run_attempts
                 WHERE workspace_id = ?1 AND run_id = ?2
                 ORDER BY attempt_number ASC",
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let rows = statement
            .query_map(
                params![workspace_id.to_string(), run_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                        row.get::<_, Option<i64>>(9)?,
                    ))
                },
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        rows.map(|row| {
            let (
                id,
                run,
                workspace,
                number,
                status,
                started,
                finished,
                error,
                failure_code,
                retryable,
            ) = row.map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            let attempt_number = u32::try_from(number).map_err(|_| {
                AutomationRunRepositoryError::new("invalid automation attempt number")
            })?;
            Ok(AutomationRunAttempt::new(
                Id::parse(&id)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                Id::parse(&run)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                Id::parse(&workspace)
                    .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?,
                attempt_number,
            )
            .with_persisted_state(
                AutomationRunStatus::parse(&status)?,
                started,
                finished,
                error,
            )
            .with_failure_metadata(failure_code, retryable.map(|value| value != 0)))
        })
        .collect()
    }

    fn retry_interrupted(
        &self,
        workspace_id: Id,
        run_id: Id,
        attempt_id: Id,
        started_at_unix_ms: i64,
    ) -> Result<Option<AutomationAction>, AutomationRunRepositoryError> {
        if started_at_unix_ms < 0 {
            return Err(AutomationRunRepositoryError::new(
                "attempt timestamp must not be negative",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        let transaction = connection
            .transaction()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let row = transaction
            .query_row(
                "SELECT runs.status, actions.action_json
                 FROM automation_runs AS runs
                 LEFT JOIN automation_run_actions AS actions ON actions.run_id = runs.id
                 WHERE runs.workspace_id = ?1 AND runs.id = ?2",
                params![workspace_id.to_string(), run_id.to_string()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let Some((status, action_json)) = row else {
            transaction
                .commit()
                .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            return Ok(None);
        };
        if status != "interrupted" {
            return Err(AutomationRunRepositoryError::new(
                "only interrupted automation runs can be retried",
            ));
        }
        let action_json = action_json.ok_or_else(|| {
            AutomationRunRepositoryError::new(
                "automation action snapshot is unavailable; manual review is required",
            )
        })?;
        let action: AutomationAction = serde_json::from_str(&action_json)
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if action.retry_safety() != roktan_domain::RetrySafety::Idempotent {
            return Err(AutomationRunRepositoryError::new(
                "automation action is not eligible for automatic retry",
            ));
        }
        let next_number: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(attempt_number), 0) + 1
                 FROM automation_run_attempts WHERE run_id = ?1",
                [run_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        transaction
            .execute(
                "INSERT INTO automation_run_attempts
                 (id, run_id, workspace_id, attempt_number, status,
                  started_at_unix_ms, finished_at_unix_ms, error)
                 VALUES (?1, ?2, ?3, ?4, 'running', ?5, NULL, NULL)",
                params![
                    attempt_id.to_string(),
                    run_id.to_string(),
                    workspace_id.to_string(),
                    next_number,
                    started_at_unix_ms
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = 'running', finished_at_unix_ms = NULL, error = NULL
                 WHERE workspace_id = ?1 AND id = ?2 AND status = 'interrupted'",
                params![workspace_id.to_string(), run_id.to_string()],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "automation run changed while retry was being claimed",
            ));
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(Some(action))
    }

    fn start_scheduled_retry(
        &self,
        workspace_id: Id,
        run_id: Id,
        attempt_id: Id,
        expected_attempt_number: u32,
        now_unix_ms: i64,
    ) -> Result<Option<AutomationAction>, AutomationRunRepositoryError> {
        if now_unix_ms < 0 || expected_attempt_number < 2 {
            return Err(AutomationRunRepositoryError::new(
                "invalid scheduled retry claim",
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| AutomationRunRepositoryError::new("SQLite connection lock poisoned"))?;
        // Acquire the SQLite write reservation before reading the schedule. With
        // deferred transactions, two workers can both read the same due row and
        // then race while upgrading to a writer. IMMEDIATE serializes claimers so
        // the second worker observes the committed deletion and returns None.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;

        let schedule = transaction
            .query_row(
                "SELECT next_attempt_number
                 FROM automation_retry_schedules
                 WHERE workspace_id = ?1 AND run_id = ?2 AND due_at_unix_ms <= ?3",
                params![workspace_id.to_string(), run_id.to_string(), now_unix_ms],
                |row| row.get::<_, u32>(0),
            )
            .optional()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if schedule != Some(expected_attempt_number) {
            transaction
                .commit()
                .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            return Ok(None);
        }

        let row = transaction
            .query_row(
                "SELECT runs.status, actions.action_json
                 FROM automation_runs AS runs
                 LEFT JOIN automation_run_actions AS actions ON actions.run_id = runs.id
                 WHERE runs.workspace_id = ?1 AND runs.id = ?2",
                params![workspace_id.to_string(), run_id.to_string()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        let Some((status, action_json)) = row else {
            transaction
                .commit()
                .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
            return Ok(None);
        };
        if status != "failed" {
            return Err(AutomationRunRepositoryError::new(
                "scheduled retry requires a failed run",
            ));
        }
        let action_json = action_json.ok_or_else(|| {
            AutomationRunRepositoryError::new(
                "automation action snapshot is unavailable; scheduled retry cannot run",
            )
        })?;
        let action: AutomationAction = serde_json::from_str(&action_json)
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if action.retry_safety() != roktan_domain::RetrySafety::Idempotent {
            return Err(AutomationRunRepositoryError::new(
                "automation action is not eligible for automatic retry",
            ));
        }

        transaction
            .execute(
                "INSERT INTO automation_run_attempts
                 (id, run_id, workspace_id, attempt_number, status,
                  started_at_unix_ms, finished_at_unix_ms, error)
                 VALUES (?1, ?2, ?3, ?4, 'running', ?5, NULL, NULL)",
                params![
                    attempt_id.to_string(),
                    run_id.to_string(),
                    workspace_id.to_string(),
                    expected_attempt_number,
                    now_unix_ms
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;

        let changed = transaction
            .execute(
                "UPDATE automation_runs
                 SET status = 'running', started_at_unix_ms = ?1,
                     finished_at_unix_ms = NULL, error = NULL
                 WHERE workspace_id = ?2 AND id = ?3 AND status = 'failed'",
                params![now_unix_ms, workspace_id.to_string(), run_id.to_string()],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if changed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "automation run changed while scheduled retry was claimed",
            ));
        }
        let removed = transaction
            .execute(
                "DELETE FROM automation_retry_schedules
                 WHERE workspace_id = ?1 AND run_id = ?2 AND next_attempt_number = ?3",
                params![
                    workspace_id.to_string(),
                    run_id.to_string(),
                    expected_attempt_number
                ],
            )
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        if removed != 1 {
            return Err(AutomationRunRepositoryError::new(
                "retry schedule changed while it was being claimed",
            ));
        }
        transaction
            .commit()
            .map_err(|error| AutomationRunRepositoryError::new(error.to_string()))?;
        Ok(Some(action))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SqliteStoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

#[cfg(test)]
mod tests {
    use super::SqliteStore;
    use roktan_application::{
        AutomationCheckpointRepository, AutomationFailureMetadata, AutomationRepository,
        AutomationRetrySchedule, AutomationRetryScheduleRepository, AutomationRun,
        AutomationRunRepository, AutomationRunStatus, CreateWorkspace, EventJournal, IngestEvent,
        WorkspaceRepository,
    };
    use roktan_core::Id;
    use roktan_domain::{AutomationAction, AutomationRule, Workspace};
    use roktan_events::EventEnvelope;
    use serde_json::json;

    #[test]
    fn failure_and_retry_schedule_commit_or_roll_back_together() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let action = AutomationAction::SwitchObsScene {
            scene_name: "Live".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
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
            50,
        )
        .with_action_snapshot(Some(action));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());
        let retry = AutomationRetrySchedule::new(run.id(), workspace.id(), 1_060, 2, 60).unwrap();

        store
            .connection
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_retry_schedule
                 BEFORE INSERT ON automation_retry_schedules
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated schedule write failure');
                 END;",
            )
            .unwrap();

        assert!(AutomationRunRepository::finish_with_failure_and_schedule(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            60,
            "temporary failure",
            AutomationFailureMetadata {
                failure_code: Some("temporary"),
                retryable: Some(true),
            },
            Some(&retry),
        )
        .is_err());
        let runs = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(runs[0].status(), AutomationRunStatus::Running);
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].status(), AutomationRunStatus::Running);
        assert_eq!(attempts[0].failure_code(), None);
        assert!(
            AutomationRetryScheduleRepository::list_due(&store, workspace.id(), 10_000, 10)
                .unwrap()
                .is_empty()
        );

        store
            .connection
            .lock()
            .unwrap()
            .execute_batch("DROP TRIGGER reject_retry_schedule;")
            .unwrap();
        AutomationRunRepository::finish_with_failure_and_schedule(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            60,
            "temporary failure",
            AutomationFailureMetadata {
                failure_code: Some("temporary"),
                retryable: Some(true),
            },
            Some(&retry),
        )
        .unwrap();
        assert_eq!(
            AutomationRunRepository::list(&store, workspace.id(), 10).unwrap()[0].status(),
            AutomationRunStatus::Failed
        );
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts[0].failure_code(), Some("temporary"));
        assert_eq!(attempts[0].retryable(), Some(true));
        assert_eq!(
            AutomationRetryScheduleRepository::list_due(&store, workspace.id(), 1_060, 10).unwrap(),
            vec![retry]
        );
    }

    #[test]
    fn retry_schedules_are_ordered_due_and_isolated_by_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();

        let action = AutomationAction::SwitchObsScene {
            scene_name: "Live".into(),
        };
        let first_rule = AutomationRule::new(
            Id::new(),
            first.id(),
            "First rule",
            "stream.started",
            action.clone(),
            true,
            25,
        )
        .unwrap();
        let second_rule = AutomationRule::new(
            Id::new(),
            second.id(),
            "Second rule",
            "stream.started",
            action.clone(),
            true,
            25,
        )
        .unwrap();
        AutomationRepository::insert(&store, &first_rule).unwrap();
        AutomationRepository::insert(&store, &second_rule).unwrap();
        let first_event = EventEnvelope::new(
            Id::new(),
            first.id(),
            "stream.started",
            1,
            26,
            "obs",
            json!({}),
        )
        .unwrap();
        let second_event = EventEnvelope::new(
            Id::new(),
            second.id(),
            "stream.started",
            1,
            26,
            "obs",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &first_event).unwrap();
        EventJournal::append(&store, &second_event).unwrap();

        let first_run = AutomationRun::started(
            Id::new(),
            first.id(),
            first_rule.id(),
            first_event.id(),
            "First rule",
            "stream.started",
            30,
        )
        .with_action_snapshot(Some(action.clone()));
        let second_run = AutomationRun::started(
            Id::new(),
            second.id(),
            second_rule.id(),
            second_event.id(),
            "Second rule",
            "stream.started",
            30,
        )
        .with_action_snapshot(Some(action));

        assert!(AutomationRunRepository::claim(&store, &first_run).unwrap());
        assert!(AutomationRunRepository::claim(&store, &second_run).unwrap());

        let later = AutomationRetrySchedule::new(first_run.id(), first.id(), 500, 3, 100).unwrap();
        let earlier = AutomationRetrySchedule::new(first_run.id(), first.id(), 300, 2, 90).unwrap();
        let other_workspace =
            AutomationRetrySchedule::new(second_run.id(), second.id(), 400, 2, 95).unwrap();

        AutomationRetryScheduleRepository::schedule(&store, &later).unwrap();
        AutomationRetryScheduleRepository::schedule(&store, &earlier).unwrap();
        AutomationRetryScheduleRepository::schedule(&store, &other_workspace).unwrap();

        let due = AutomationRetryScheduleRepository::list_due(&store, first.id(), 400, 10).unwrap();
        assert_eq!(due, vec![earlier]);
        assert_eq!(
            AutomationRetryScheduleRepository::list_due(&store, second.id(), 400, 10).unwrap(),
            vec![other_workspace]
        );

        assert!(
            AutomationRetryScheduleRepository::remove(&store, first.id(), first_run.id()).unwrap()
        );
        assert!(
            !AutomationRetryScheduleRepository::remove(&store, second.id(), first_run.id())
                .unwrap()
        );
        assert!(
            AutomationRetryScheduleRepository::list_due(&store, first.id(), 1_000, 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn scheduled_retry_claim_is_due_numbered_workspace_scoped_and_atomic() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();

        let action = AutomationAction::SwitchObsScene {
            scene_name: "Snapshot scene".into(),
        };
        let rule = AutomationRule::new(
            Id::new(),
            first.id(),
            "Switch scene",
            "stream.started",
            action.clone(),
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            first.id(),
            "stream.started",
            1,
            40,
            "obs",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &event).unwrap();

        let run = AutomationRun::started(
            Id::new(),
            first.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            50,
        )
        .with_action_snapshot(Some(action.clone()));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());
        AutomationRunRepository::finish_with_failure(
            &store,
            first.id(),
            rule.id(),
            event.id(),
            60,
            "temporary integration failure",
            AutomationFailureMetadata {
                failure_code: Some("temporary"),
                retryable: Some(true),
            },
        )
        .unwrap();

        let schedule = AutomationRetrySchedule::new(run.id(), first.id(), 100, 2, 60).unwrap();
        AutomationRetryScheduleRepository::schedule(&store, &schedule).unwrap();

        assert!(AutomationRunRepository::start_scheduled_retry(
            &store,
            first.id(),
            run.id(),
            Id::new(),
            2,
            99,
        )
        .unwrap()
        .is_none());
        assert!(AutomationRunRepository::start_scheduled_retry(
            &store,
            second.id(),
            run.id(),
            Id::new(),
            2,
            100,
        )
        .unwrap()
        .is_none());
        assert!(AutomationRunRepository::start_scheduled_retry(
            &store,
            first.id(),
            run.id(),
            Id::new(),
            3,
            100,
        )
        .unwrap()
        .is_none());

        let attempt_id = Id::new();
        let claimed = AutomationRunRepository::start_scheduled_retry(
            &store,
            first.id(),
            run.id(),
            attempt_id,
            2,
            100,
        )
        .unwrap();
        assert_eq!(claimed, Some(action));

        let attempts =
            AutomationRunRepository::list_attempts(&store, first.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].id(), attempt_id);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Running);
        assert_eq!(attempts[1].started_at_unix_ms(), 100);
        assert_eq!(
            AutomationRunRepository::list(&store, first.id(), 10).unwrap()[0].status(),
            AutomationRunStatus::Running
        );
        assert!(
            AutomationRetryScheduleRepository::list_due(&store, first.id(), 1_000, 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn persists_and_lists_automation_rules_with_workspace_isolation() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();

        let rule = AutomationRule::new(
            Id::new(),
            first.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();

        let first_rules = AutomationRepository::list(&store, first.id()).unwrap();
        let second_rules = AutomationRepository::list(&store, second.id()).unwrap();
        assert_eq!(first_rules, vec![rule]);
        assert!(second_rules.is_empty());
    }

    #[test]
    fn updates_automation_enabled_state_and_rejects_cross_workspace_access() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();
        let rule = AutomationRule::new(
            Id::new(),
            first.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();

        assert!(store
            .set_enabled(second.id(), rule.id(), false, 40)
            .unwrap()
            .is_none());
        let updated = store
            .set_enabled(first.id(), rule.id(), false, 40)
            .unwrap()
            .unwrap();
        assert!(!updated.enabled());
        assert_eq!(updated.updated_at_unix_ms(), 40);
        assert!(store.set_enabled(first.id(), rule.id(), true, 39).is_err());
    }

    #[test]
    fn claims_automation_runs_once_and_persists_completion() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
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
            50,
        )
        .with_action_snapshot(Some(rule.action().clone()));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());

        let duplicate = AutomationRun::started(
            Id::new(),
            workspace.id(),
            rule.id(),
            event.id(),
            rule.name(),
            event.event_type(),
            51,
        );
        assert!(!AutomationRunRepository::claim(&store, &duplicate).unwrap());

        AutomationRunRepository::finish(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            AutomationRunStatus::Succeeded,
            60,
            None,
        )
        .unwrap();

        let runs = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status(), AutomationRunStatus::Succeeded);
        assert_eq!(runs[0].finished_at_unix_ms(), Some(60));
        assert_eq!(runs[0].error(), None);
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].attempt_number(), 1);
        assert_eq!(attempts[0].status(), AutomationRunStatus::Succeeded);
        assert_eq!(attempts[0].finished_at_unix_ms(), Some(60));
        assert_eq!(
            runs[0].action_snapshot(),
            Some(&AutomationAction::SwitchObsScene {
                scene_name: "Live".into()
            })
        );
    }

    #[test]
    fn persists_integration_failure_contract_per_attempt() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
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
            50,
        )
        .with_action_snapshot(Some(rule.action().clone()));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());

        AutomationRunRepository::finish_with_failure(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            60,
            "OBS connection timed out",
            AutomationFailureMetadata {
                failure_code: Some("connection.timeout"),
                retryable: Some(true),
            },
        )
        .unwrap();

        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].failure_code(), Some("connection.timeout"));
        assert_eq!(attempts[0].retryable(), Some(true));
    }

    #[test]
    fn rolls_back_run_completion_when_failure_metadata_cannot_be_persisted() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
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
            50,
        )
        .with_action_snapshot(Some(rule.action().clone()));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());

        store
            .connection
            .lock()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_failure_metadata
                 BEFORE UPDATE OF failure_code ON automation_run_attempts
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated metadata write failure');
                 END;",
            )
            .unwrap();

        assert!(AutomationRunRepository::finish_with_failure(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            60,
            "OBS connection timed out",
            AutomationFailureMetadata {
                failure_code: Some("connection.timeout"),
                retryable: Some(true),
            },
        )
        .is_err());

        let runs = AutomationRunRepository::list(&store, workspace.id(), 10).unwrap();
        assert_eq!(runs[0].status(), AutomationRunStatus::Running);
        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].status(), AutomationRunStatus::Running);
        assert_eq!(attempts[0].failure_code(), None);
    }

    #[test]
    fn retries_interrupted_idempotent_run_with_a_new_attempt() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let rule = AutomationRule::new(
            Id::new(),
            workspace.id(),
            "Switch to live",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &rule).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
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
            50,
        )
        .with_action_snapshot(Some(rule.action().clone()));
        assert!(AutomationRunRepository::claim(&store, &run).unwrap());
        assert_eq!(
            AutomationRunRepository::interrupt_running(&store, workspace.id(), 60).unwrap(),
            1
        );
        let retried_action = AutomationRunRepository::retry_interrupted(
            &store,
            workspace.id(),
            run.id(),
            Id::new(),
            70,
        )
        .unwrap()
        .unwrap();
        assert_eq!(retried_action, rule.action().clone());
        AutomationRunRepository::finish(
            &store,
            workspace.id(),
            rule.id(),
            event.id(),
            AutomationRunStatus::Succeeded,
            80,
            None,
        )
        .unwrap();

        let attempts =
            AutomationRunRepository::list_attempts(&store, workspace.id(), run.id()).unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].attempt_number(), 1);
        assert_eq!(attempts[0].status(), AutomationRunStatus::Interrupted);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].status(), AutomationRunStatus::Succeeded);
        assert_eq!(attempts[1].started_at_unix_ms(), 70);
    }

    #[test]
    fn interrupts_running_automation_runs_per_workspace_without_retrying_them() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();

        let first_rule = AutomationRule::new(
            Id::new(),
            first.id(),
            "First rule",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        let second_rule = AutomationRule::new(
            Id::new(),
            second.id(),
            "Second rule",
            "stream.started",
            AutomationAction::SwitchObsScene {
                scene_name: "Live".into(),
            },
            true,
            30,
        )
        .unwrap();
        AutomationRepository::insert(&store, &first_rule).unwrap();
        AutomationRepository::insert(&store, &second_rule).unwrap();

        let first_event = EventEnvelope::new(
            Id::new(),
            first.id(),
            "stream.started",
            1,
            40,
            "obs",
            json!({}),
        )
        .unwrap();
        let second_event = EventEnvelope::new(
            Id::new(),
            second.id(),
            "stream.started",
            1,
            40,
            "obs",
            json!({}),
        )
        .unwrap();
        EventJournal::append(&store, &first_event).unwrap();
        EventJournal::append(&store, &second_event).unwrap();

        let first_run = AutomationRun::started(
            Id::new(),
            first.id(),
            first_rule.id(),
            first_event.id(),
            first_rule.name(),
            first_event.event_type(),
            50,
        );
        let second_run = AutomationRun::started(
            Id::new(),
            second.id(),
            second_rule.id(),
            second_event.id(),
            second_rule.name(),
            second_event.event_type(),
            50,
        );
        assert!(AutomationRunRepository::claim(&store, &first_run).unwrap());
        assert!(AutomationRunRepository::claim(&store, &second_run).unwrap());

        assert_eq!(
            AutomationRunRepository::interrupt_running(&store, first.id(), 45).unwrap(),
            1
        );
        let first_attempts =
            AutomationRunRepository::list_attempts(&store, first.id(), first_run.id()).unwrap();
        assert_eq!(first_attempts.len(), 1);
        assert_eq!(first_attempts[0].status(), AutomationRunStatus::Interrupted);
        let second_attempts =
            AutomationRunRepository::list_attempts(&store, second.id(), second_run.id()).unwrap();
        assert_eq!(second_attempts.len(), 1);
        assert_eq!(second_attempts[0].status(), AutomationRunStatus::Running);

        let first_runs = AutomationRunRepository::list(&store, first.id(), 10).unwrap();
        let second_runs = AutomationRunRepository::list(&store, second.id(), 10).unwrap();
        assert_eq!(first_runs[0].status(), AutomationRunStatus::Interrupted);
        assert_eq!(first_runs[0].finished_at_unix_ms(), Some(50));
        assert!(first_runs[0].error().unwrap().contains("may or may not"));
        assert_eq!(second_runs[0].status(), AutomationRunStatus::Running);

        let duplicate = AutomationRun::started(
            Id::new(),
            first.id(),
            first_rule.id(),
            first_event.id(),
            first_rule.name(),
            first_event.event_type(),
            60,
        );
        assert!(!AutomationRunRepository::claim(&store, &duplicate).unwrap());
        assert!(AutomationRunRepository::interrupt_running(&store, first.id(), -1).is_err());
    }

    #[test]
    fn persists_monotonic_automation_checkpoints_per_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();
        WorkspaceRepository::insert(&store, &second).unwrap();

        assert_eq!(
            AutomationCheckpointRepository::load(&store, first.id()).unwrap(),
            0
        );
        AutomationCheckpointRepository::save(&store, first.id(), 12).unwrap();
        AutomationCheckpointRepository::save(&store, first.id(), 8).unwrap();
        AutomationCheckpointRepository::save(&store, second.id(), 4).unwrap();

        assert_eq!(
            AutomationCheckpointRepository::load(&store, first.id()).unwrap(),
            12
        );
        assert_eq!(
            AutomationCheckpointRepository::load(&store, second.id()).unwrap(),
            4
        );
        assert!(AutomationCheckpointRepository::save(&store, first.id(), -1).is_err());
    }

    #[test]
    fn persists_workspace_through_application_use_case() {
        let store = SqliteStore::in_memory().unwrap();
        let use_case = CreateWorkspace::new(&store);

        let created = use_case.execute("Creator Studio").unwrap();
        let loaded = store.get(created.id()).unwrap().unwrap();

        assert_eq!(loaded, created);
    }

    #[test]
    fn lists_workspaces_in_deterministic_order() {
        let store = SqliteStore::in_memory().unwrap();
        let first = Workspace::new(Id::new(), "First", 10).unwrap();
        let second = Workspace::new(Id::new(), "Second", 20).unwrap();

        WorkspaceRepository::insert(&store, &second).unwrap();
        WorkspaceRepository::insert(&store, &first).unwrap();

        let listed = WorkspaceRepository::list(&store).unwrap();
        assert_eq!(listed, vec![first, second]);
    }

    #[test]
    fn returns_none_for_unknown_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        assert!(store.get(Id::new()).unwrap().is_none());
    }

    #[test]
    fn appends_and_reads_events_in_sequence_order() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();

        let first = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            20,
            "obs",
            json!({"scene": "Starting"}),
        )
        .unwrap();
        let second = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.ended",
            1,
            30,
            "obs",
            json!({"reason": "stopped"}),
        )
        .unwrap();

        let first_sequence = store.append(&first).unwrap();
        let second_sequence = store.append(&second).unwrap();
        assert!(second_sequence > first_sequence);

        let entries = store.read_after(workspace.id(), 0, 10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].event(), &first);
        assert_eq!(entries[1].event(), &second);
        assert!(entries[0].sequence() < entries[1].sequence());
    }

    #[test]
    fn appending_identical_event_is_idempotent() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            20,
            "obs",
            json!({"scene": "Starting"}),
        )
        .unwrap();

        let first = store.append(&event).unwrap();
        let retry = store.append(&event).unwrap();

        assert_eq!(first, retry);
        assert_eq!(store.read_after(workspace.id(), 0, 10).unwrap().len(), 1);
    }

    #[test]
    fn rejects_reused_event_id_with_different_content() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let event_id = Id::new();
        let original = EventEnvelope::new(
            event_id,
            workspace.id(),
            "stream.started",
            1,
            20,
            "obs",
            json!({"scene": "Starting"}),
        )
        .unwrap();
        let conflicting = EventEnvelope::new(
            event_id,
            workspace.id(),
            "stream.started",
            1,
            20,
            "obs",
            json!({"scene": "Live"}),
        )
        .unwrap();

        store.append(&original).unwrap();
        let error = store.append(&conflicting).unwrap_err();

        assert!(error.to_string().contains("event ID collision"));
        assert_eq!(store.read_after(workspace.id(), 0, 10).unwrap().len(), 1);
    }

    #[test]
    fn event_reads_are_isolated_by_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        let first_workspace = Workspace::new(Id::new(), "First", 10).unwrap();
        let second_workspace = Workspace::new(Id::new(), "Second", 20).unwrap();
        WorkspaceRepository::insert(&store, &first_workspace).unwrap();
        WorkspaceRepository::insert(&store, &second_workspace).unwrap();

        let first_event = EventEnvelope::new(
            Id::new(),
            first_workspace.id(),
            "stream.started",
            1,
            30,
            "obs",
            json!({"workspace": "first"}),
        )
        .unwrap();
        let second_event = EventEnvelope::new(
            Id::new(),
            second_workspace.id(),
            "stream.started",
            1,
            40,
            "obs",
            json!({"workspace": "second"}),
        )
        .unwrap();
        store.append(&first_event).unwrap();
        store.append(&second_event).unwrap();

        let first_entries = store.read_after(first_workspace.id(), 0, 10).unwrap();
        let second_entries = store.read_after(second_workspace.id(), 0, 10).unwrap();

        assert_eq!(first_entries.len(), 1);
        assert_eq!(first_entries[0].event(), &first_event);
        assert_eq!(second_entries.len(), 1);
        assert_eq!(second_entries[0].event(), &second_event);
    }

    #[test]
    fn reads_events_after_a_checkpoint() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "chat.message",
            1,
            20,
            "platform",
            json!({"text": "hello"}),
        )
        .unwrap();
        let sequence = store.append(&event).unwrap();

        assert!(store
            .read_after(workspace.id(), sequence, 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn ingests_event_durably_before_notifying_subscribers() {
        let store = SqliteStore::in_memory().unwrap();
        let workspace = Workspace::new(Id::new(), "Studio", 10).unwrap();
        WorkspaceRepository::insert(&store, &workspace).unwrap();
        let router = roktan_events::EventRouter::new();
        let receiver = router.subscribe().unwrap();
        let use_case = IngestEvent::new(&store, router);
        let event = EventEnvelope::new(
            Id::new(),
            workspace.id(),
            "stream.started",
            1,
            20,
            "obs",
            json!({"scene": "Starting"}),
        )
        .unwrap();

        let result = use_case.execute(&event).unwrap();

        assert_eq!(result.notified_subscribers(), 1);
        assert_eq!(receiver.recv().unwrap(), event);
        assert_eq!(
            store.read_after(workspace.id(), 0, 10).unwrap()[0].sequence(),
            result.sequence()
        );
    }

    #[test]
    fn rejects_event_for_unknown_workspace() {
        let store = SqliteStore::in_memory().unwrap();
        let event = EventEnvelope::new(
            Id::new(),
            Id::new(),
            "stream.started",
            1,
            20,
            "obs",
            json!({}),
        )
        .unwrap();

        assert!(store.append(&event).is_err());
    }
}
