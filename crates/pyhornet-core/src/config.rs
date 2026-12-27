use crate::debugger::InstrumentationLevel;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: ThemeMode,
    pub workspace_dir: String,
    pub default_instrumentation: InstrumentationLevel,
    pub log_level: String,
    pub redact_secrets: bool,
    pub auto_save_workflows: bool,
    pub first_launch_completed: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            workspace_dir: default_workspace_dir().to_string_lossy().into_owned(),
            default_instrumentation: InstrumentationLevel::Standard,
            log_level: "info".to_string(),
            redact_secrets: true,
            auto_save_workflows: true,
            first_launch_completed: false,
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PyHornet")
}

pub fn default_database_path() -> PathBuf {
    app_data_dir().join("pyhornet.db")
}

pub fn default_logs_dir() -> PathBuf {
    app_data_dir().join("logs")
}

pub fn default_workspace_dir() -> PathBuf {
    dirs::document_dir()
        .unwrap_or_else(app_data_dir)
        .join("PyHornetProjects")
}

/// Redact values for keys that resemble credentials, secrets, or tokens.
pub fn redact_if_sensitive(key: &str, value: &str, enabled: bool) -> String {
    if !enabled {
        return value.to_string();
    }
    let lower = key.to_ascii_lowercase();
    let sensitive_tokens = [
        "secret",
        "password",
        "passwd",
        "token",
        "api_key",
        "apikey",
        "private_key",
        "auth",
        "credential",
        "cookie",
    ];
    if sensitive_tokens.iter().any(|tok| lower.contains(tok)) {
        "[REDACTED]".to_string()
    } else {
        value.to_string()
    }
}
