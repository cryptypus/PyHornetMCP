use crate::process::Architecture;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PythonRuntimeInfo {
    pub id: String,
    pub executable_path: String,
    pub version: String,
    pub architecture: Architecture,
    pub is_embedded: bool,
    pub is_venv: bool,
    pub site_packages: Option<String>,
    pub has_debugpy: bool,
    pub has_pip: bool,
    pub discovery_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeConfig {
    pub id: String,
    pub name: String,
    pub interpreter_path: String,
    pub venv_path: Option<String>,
    pub working_dir: Option<String>,
    pub env_vars: BTreeMap<String, String>,
    pub launch_args: Vec<String>,
    pub updated_at: String,
}
