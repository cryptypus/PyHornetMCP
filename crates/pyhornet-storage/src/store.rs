use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use pyhornet_core::config::AppSettings;
use pyhornet_core::debugger::SavedDebugTarget;
use pyhornet_core::events::RuntimeEvent;
use pyhornet_core::plugin::PluginManifest;
use pyhornet_core::process::ProcessInfo;
use pyhornet_core::profiler::ProfileSession;
use pyhornet_core::project::ProjectRecord;
use pyhornet_core::runtime::RuntimeConfig;
use pyhornet_core::script::ScriptEntry;
use pyhornet_core::workflow::{WorkflowDefinition, WorkflowExecutionRecord};
use pyhornet_core::{PyHornetError, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::migrations::run_migrations;

/// Thread-safe SQLite-backed persistence layer for PyHornet CLI and Studio.
#[derive(Clone)]
pub struct Storage {
    conn: Arc<Mutex<Connection>>,
}

impl Storage {
    /// Open or create a persistent SQLite database at `path` with WAL mode enabled.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)
            .map_err(|e| PyHornetError::Storage(format!("failed to open SQLite DB: {e}")))?;
        configure_connection(&mut conn)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Open an isolated in-memory SQLite database (useful for tests).
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()
            .map_err(|e| PyHornetError::Storage(format!("failed to open in-memory DB: {e}")))?;
        configure_connection(&mut conn)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| PyHornetError::Storage("storage mutex poisoned".to_string()))
    }

    pub fn schema_version(&self) -> Result<i64> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))
    }

    // ---- Projects ----

    pub fn upsert_project(&self, project: &ProjectRecord) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(project)?;
        conn.execute(
            "INSERT INTO projects (id, name, directory, payload_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               directory = excluded.directory,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![
                project.id,
                project.name,
                project.directory,
                json,
                project.created_at,
                project.updated_at
            ],
        )
        .map_err(|e| PyHornetError::Storage(format!("failed to save project: {e}")))?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM projects ORDER BY updated_at DESC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let json = row.map_err(|e| PyHornetError::Storage(e.to_string()))?;
            out.push(serde_json::from_str(&json)?);
        }
        Ok(out)
    }

    pub fn delete_project(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM projects WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    // ---- Workflows & Version History ----

    pub fn save_workflow(&self, workflow: &WorkflowDefinition) -> Result<i64> {
        let mut conn = self.lock_conn()?;
        let json = serde_json::to_string(workflow)?;
        let tx = conn
            .transaction()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO workflows (id, name, enabled, payload_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               enabled = excluded.enabled,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![
                workflow.id,
                workflow.name,
                workflow.enabled as i32,
                json,
                workflow.created_at,
                workflow.updated_at
            ],
        )
        .map_err(|e| PyHornetError::Storage(format!("failed to save workflow: {e}")))?;

        let next_ver: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(version_num), 0) + 1 FROM workflow_versions WHERE workflow_id = ?1",
                params![workflow.id],
                |row| row.get(0),
            )
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO workflow_versions (workflow_id, version_num, payload_json, saved_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![workflow.id, next_ver, json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| PyHornetError::Storage(format!("failed to record workflow version: {e}")))?;

        tx.commit()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(next_ver)
    }

    pub fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM workflows ORDER BY updated_at DESC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    pub fn get_workflow(&self, id_or_name: &str) -> Result<Option<WorkflowDefinition>> {
        let conn = self.lock_conn()?;
        let row: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM workflows WHERE id = ?1 OR lower(name) = lower(?1) LIMIT 1",
                params![id_or_name],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        match row {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    pub fn list_workflow_versions(&self, workflow_id: &str) -> Result<Vec<(i64, String, WorkflowDefinition)>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT version_num, saved_at, payload_json FROM workflow_versions
                 WHERE workflow_id = ?1 ORDER BY version_num DESC",
            )
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![workflow_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (v, saved_at, json) = row.map_err(|e| PyHornetError::Storage(e.to_string()))?;
            out.push((v, saved_at, serde_json::from_str(&json)?));
        }
        Ok(out)
    }

    pub fn delete_workflow(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM workflows WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    pub fn save_workflow_run(&self, record: &WorkflowExecutionRecord) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(record)?;
        let status = serde_json::to_string(&record.status)?;
        conn.execute(
            "INSERT INTO workflow_runs (run_id, workflow_id, status, started_at, finished_at, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(run_id) DO UPDATE SET
               status = excluded.status,
               finished_at = excluded.finished_at,
               payload_json = excluded.payload_json",
            params![
                record.run_id,
                record.workflow_id,
                status,
                record.started_at,
                record.finished_at,
                json
            ],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_workflow_runs(&self, limit: usize) -> Result<Vec<WorkflowExecutionRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM workflow_runs ORDER BY started_at DESC LIMIT ?1")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    // ---- Scripts ----

    pub fn save_script(&self, script: &ScriptEntry) -> Result<()> {
        let mut conn = self.lock_conn()?;
        let json = serde_json::to_string(script)?;
        let tx = conn
            .transaction()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        tx.execute(
            "INSERT INTO scripts (id, name, folder, version, payload_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               folder = excluded.folder,
               version = excluded.version,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![
                script.id,
                script.name,
                script.folder,
                script.version,
                json,
                script.created_at,
                script.updated_at
            ],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        tx.execute(
            "INSERT INTO script_versions (script_id, version_num, content, saved_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![script.id, script.version, script.content, Utc::now().to_rfc3339()],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        tx.commit()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_scripts(&self) -> Result<Vec<ScriptEntry>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM scripts ORDER BY folder ASC, name ASC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    pub fn delete_script(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM scripts WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    // ---- Runtime Configs ----

    pub fn save_runtime_config(&self, cfg: &RuntimeConfig) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(cfg)?;
        conn.execute(
            "INSERT INTO runtime_configs (id, name, interpreter_path, payload_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               interpreter_path = excluded.interpreter_path,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![cfg.id, cfg.name, cfg.interpreter_path, json, cfg.updated_at],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_runtime_configs(&self) -> Result<Vec<RuntimeConfig>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM runtime_configs ORDER BY updated_at DESC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    pub fn delete_runtime_config(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM runtime_configs WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    // ---- Profiling Sessions ----

    pub fn save_profile_session(&self, session: &ProfileSession) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(session)?;
        conn.execute(
            "INSERT INTO profiling_sessions (id, name, script_path, started_at, duration_ms, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET payload_json = excluded.payload_json",
            params![
                session.id,
                session.name,
                session.script_path,
                session.started_at,
                session.duration_ms,
                json
            ],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_profile_sessions(&self) -> Result<Vec<ProfileSession>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM profiling_sessions ORDER BY started_at DESC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    // ---- Event Logs ----

    pub fn append_event(&self, event: &RuntimeEvent) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(event)?;
        let cat = serde_json::to_string(&event.category)?;
        let sev = serde_json::to_string(&event.severity)?;
        conn.execute(
            "INSERT OR REPLACE INTO event_logs (id, timestamp, category, severity, pid, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![event.id, event.timestamp, cat, sev, event.pid, json],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_events(&self, limit: usize) -> Result<Vec<RuntimeEvent>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM event_logs ORDER BY timestamp DESC LIMIT ?1")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    pub fn clear_events(&self) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM event_logs", [])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    // ---- Plugins & Recent Processes ----

    pub fn save_plugin(&self, plugin: &PluginManifest) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(plugin)?;
        conn.execute(
            "INSERT INTO plugins (id, enabled, approved, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               enabled = excluded.enabled,
               approved = excluded.approved,
               payload_json = excluded.payload_json",
            params![plugin.id, plugin.enabled as i32, plugin.approved as i32, json],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_plugins(&self) -> Result<Vec<PluginManifest>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM plugins ORDER BY id ASC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(|e| PyHornetError::Storage(e.to_string()))?)?);
        }
        Ok(out)
    }

    pub fn record_recent_process(&self, proc_info: &ProcessInfo) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(proc_info)?;
        conn.execute(
            "INSERT INTO recent_processes (pid, base_name, seen_at, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(pid) DO UPDATE SET
               base_name = excluded.base_name,
               seen_at = excluded.seen_at,
               payload_json = excluded.payload_json",
            params![proc_info.pid, proc_info.base_name, Utc::now().to_rfc3339(), json],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    // ---- App Settings ----

    pub fn get_settings(&self) -> Result<AppSettings> {
        let conn = self.lock_conn()?;
        let row: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        match row {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(settings)?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json, updated_at)
             VALUES ('app_settings', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET
               value_json = excluded.value_json,
               updated_at = excluded.updated_at",
            params![json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn get_json_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let conn = self.lock_conn()?;
        let row: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        match row {
            Some(json) => Ok(serde_json::from_str(&json).ok()),
            None => Ok(None),
        }
    }

    pub fn save_json_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(value)?;
        conn.execute(
            "INSERT INTO app_settings (key, value_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
               value_json = excluded.value_json,
               updated_at = excluded.updated_at",
            params![key, json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    // ---- Custom Payloads & Injection Execution History ----

    pub fn save_custom_payload_json(
        &self,
        id: &str,
        name: &str,
        category: &str,
        folder: &str,
        created_at: &str,
        updated_at: &str,
        payload_json: &str,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO custom_payloads (id, name, category, folder, payload_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               category = excluded.category,
               folder = excluded.folder,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![id, name, category, folder, payload_json, created_at, updated_at],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_custom_payloads_json(&self) -> Result<Vec<String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM custom_payloads ORDER BY folder ASC, name ASC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| PyHornetError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn delete_custom_payload(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM custom_payloads WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    pub fn append_injection_history_json(
        &self,
        execution_id: &str,
        pid: u32,
        timestamp: &str,
        ok: bool,
        payload_json: &str,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO injection_history (execution_id, pid, timestamp, ok, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![execution_id, pid, timestamp, ok as i32, payload_json],
        )
        .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn list_injection_history_json(&self, limit: usize) -> Result<Vec<String>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM injection_history ORDER BY timestamp DESC LIMIT ?1")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| PyHornetError::Storage(e.to_string()))?);
        }
        Ok(out)
    }

    pub fn clear_injection_history(&self) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM injection_history", [])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(())
    }

    // ---- Saved / Frequently Used Debug Targets ----

    pub fn save_debug_target(&self, target: &SavedDebugTarget) -> Result<()> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(target)?;
        conn.execute(
            "INSERT INTO debug_configs (id, project_id, name, payload_json, updated_at)
             VALUES (?1, NULL, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               payload_json = excluded.payload_json,
               updated_at = excluded.updated_at",
            params![target.id, target.name, json, target.last_used_at],
        )
        .map_err(|e| PyHornetError::Storage(format!("failed to save debug target: {e}")))?;
        Ok(())
    }

    pub fn list_debug_targets(&self) -> Result<Vec<SavedDebugTarget>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT payload_json FROM debug_configs ORDER BY updated_at DESC")
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|e| PyHornetError::Storage(e.to_string()))?;
            if let Ok(item) = serde_json::from_str::<SavedDebugTarget>(&raw) {
                out.push(item);
            }
        }
        out.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.last_used_at.cmp(&a.last_used_at)));
        Ok(out)
    }

    pub fn delete_debug_target(&self, id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let changed = conn
            .execute("DELETE FROM debug_configs WHERE id = ?1", params![id])
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(changed > 0)
    }

    // ---- Batch & Maintenance Helpers ----

    /// Insert a batch of runtime events inside a single SQLite transaction using a prepared statement.
    pub fn append_events_batch(&self, events: &[RuntimeEvent]) -> Result<usize> {
        if events.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| PyHornetError::Storage(format!("failed to start event batch tx: {e}")))?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO event_logs (id, timestamp, category, severity, pid, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| PyHornetError::Storage(e.to_string()))?;
            for ev in events {
                let json = serde_json::to_string(ev)?;
                let category = serde_json::to_string(&ev.category)?;
                let severity = serde_json::to_string(&ev.severity)?;
                stmt.execute(params![ev.id, ev.timestamp, category, severity, ev.pid, json])
                    .map_err(|e| PyHornetError::Storage(e.to_string()))?;
            }
        }
        tx.commit()
            .map_err(|e| PyHornetError::Storage(format!("failed to commit event batch tx: {e}")))?;
        Ok(events.len())
    }

    /// Delete obsolete event log entries, keeping only the newest `keep_latest` rows.
    pub fn prune_old_events(&self, keep_latest: usize) -> Result<usize> {
        let conn = self.lock_conn()?;
        let deleted = conn
            .execute(
                "DELETE FROM event_logs WHERE id NOT IN (
                    SELECT id FROM event_logs ORDER BY timestamp DESC LIMIT ?1
                 )",
                params![keep_latest as i64],
            )
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(deleted)
    }

    /// Delete obsolete injection history rows, keeping only the newest `keep_latest` rows.
    pub fn prune_injection_history(&self, keep_latest: usize) -> Result<usize> {
        let conn = self.lock_conn()?;
        let deleted = conn
            .execute(
                "DELETE FROM injection_history WHERE execution_id NOT IN (
                    SELECT execution_id FROM injection_history ORDER BY timestamp DESC LIMIT ?1
                 )",
                params![keep_latest as i64],
            )
            .map_err(|e| PyHornetError::Storage(e.to_string()))?;
        Ok(deleted)
    }
}

fn configure_connection(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -8000;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 67108864;",
    )
    .map_err(|e| PyHornetError::Storage(format!("failed to configure SQLite PRAGMAs: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyhornet_core::config::ThemeMode;
    use pyhornet_core::events::{EventCategory, EventSeverity};
    use pyhornet_core::workflow::{ExecutionSettings, WORKFLOW_SCHEMA_VERSION};
    use std::collections::BTreeMap;

    #[test]
    fn migrations_apply_cleanly_and_are_idempotent() {
        let db_path = std::env::temp_dir().join(format!(
            "pyhornet_storage_mig_{}.db",
            uuid::Uuid::new_v4()
        ));
        {
            let store = Storage::open(&db_path).unwrap();
            assert_eq!(store.schema_version().unwrap(), 4);
        }
        {
            let reopened = Storage::open(&db_path).unwrap();
            assert_eq!(reopened.schema_version().unwrap(), 4);
        }
        let _ = fs::remove_file(&db_path);
        let _ = fs::remove_file(db_path.with_extension("db-wal"));
        let _ = fs::remove_file(db_path.with_extension("db-shm"));
    }

    #[test]
    fn persists_workflows_and_version_history_across_reopen() {
        let db_path = std::env::temp_dir().join(format!(
            "pyhornet_storage_wf_{}.db",
            uuid::Uuid::new_v4()
        ));
        let wf = WorkflowDefinition {
            schema_version: WORKFLOW_SCHEMA_VERSION,
            id: "wf-1".to_string(),
            name: "startup-monitor".to_string(),
            description: "Inspect runtime after startup".to_string(),
            enabled: true,
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            nodes: vec![],
            edges: vec![],
            variables: BTreeMap::new(),
            execution_settings: ExecutionSettings::default(),
        };

        {
            let store = Storage::open(&db_path).unwrap();
            assert_eq!(store.save_workflow(&wf).unwrap(), 1);
            assert_eq!(store.save_workflow(&wf).unwrap(), 2);
        }
        {
            let store = Storage::open(&db_path).unwrap();
            let list = store.list_workflows().unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].name, "startup-monitor");
            let versions = store.list_workflow_versions("wf-1").unwrap();
            assert_eq!(versions.len(), 2);
            assert_eq!(versions[0].0, 2);
        }

        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn roundtrips_events_and_settings() {
        let store = Storage::open_in_memory().unwrap();
        let mut settings = store.get_settings().unwrap();
        settings.theme = ThemeMode::Light;
        store.save_settings(&settings).unwrap();
        assert_eq!(store.get_settings().unwrap().theme, ThemeMode::Light);

        let ev = RuntimeEvent {
            id: "ev-1".to_string(),
            timestamp: Utc::now().to_rfc3339(),
            category: EventCategory::Import,
            severity: EventSeverity::Info,
            pid: 4820,
            thread_id: 1,
            module: Some("json".to_string()),
            function: None,
            source_file: None,
            source_line: None,
            message: "Imported json".to_string(),
            metadata: serde_json::json!({"ok": true}),
        };
        store.append_event(&ev).unwrap();
        let events = store.list_events(10).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "ev-1");
    }
}
