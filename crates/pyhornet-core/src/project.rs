use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkKind {
    FastApi,
    Flask,
    Django,
    PySide,
    PyQt,
    Standard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencySpec {
    pub name: String,
    pub version_constraint: Option<String>,
    pub source_file: String,
    pub is_dev: bool,
    pub installed_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    MissingDependency,
    VersionConflict,
    UnusedDependency,
    MissingImport,
    CircularImport,
    MultipleVirtualEnvs,
    PythonVersionIncompatible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectIssue {
    pub kind: IssueKind,
    pub severity: String,
    pub message: String,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAnalysis {
    pub directory: String,
    pub detected_manifests: Vec<String>,
    pub virtual_envs: Vec<String>,
    pub entry_points: Vec<String>,
    pub packages: Vec<String>,
    pub frameworks: Vec<FrameworkKind>,
    pub python_requires: Option<String>,
    pub dependencies: Vec<DependencySpec>,
    pub dependency_graph: Vec<DependencyEdge>,
    pub issues: Vec<ProjectIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDebugConfig {
    pub instrumentation_level: String,
    pub stop_on_entry: bool,
    pub just_my_code: bool,
}

impl Default for ProjectDebugConfig {
    fn default() -> Self {
        Self {
            instrumentation_level: "standard".to_string(),
            stop_on_entry: false,
            just_my_code: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProfileConfig {
    pub capture_memory: bool,
    pub sample_interval_ms: u32,
}

impl Default for ProjectProfileConfig {
    fn default() -> Self {
        Self {
            capture_memory: true,
            sample_interval_ms: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub directory: String,
    pub interpreter_path: Option<String>,
    pub venv_path: Option<String>,
    pub entry_point: Option<String>,
    pub frameworks: Vec<FrameworkKind>,
    pub dependencies: Vec<DependencySpec>,
    pub env_vars: BTreeMap<String, String>,
    pub launch_args: Vec<String>,
    pub debug_config: ProjectDebugConfig,
    pub profile_config: ProjectProfileConfig,
    pub workflow_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}
