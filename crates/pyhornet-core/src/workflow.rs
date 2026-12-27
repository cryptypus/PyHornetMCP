use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const WORKFLOW_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowNodeKind {
    // Triggers
    TriggerAppStarted,
    TriggerAppExited,
    TriggerRuntimeAvailable,
    TriggerProcessDetected,
    TriggerFunctionExecuted,
    TriggerBreakpointHit,
    TriggerExceptionOccurred,
    TriggerScheduledTime,
    TriggerAfterDelay,
    TriggerFileChanged,
    TriggerManual,
    // Actions & Control Flow
    ActionExecuteScript,
    ActionExecuteFunction,
    ActionStartApp,
    ActionStopApp,
    ActionPauseDebug,
    ActionResumeDebug,
    ActionSetBreakpoint,
    ActionCaptureSnapshot,
    ActionCollectVariables,
    ActionLogMessage,
    ActionNotify,
    ActionWait,
    ActionSetVariable,
    ActionCondition,
    ActionLoop,
    ActionParallel,
    ActionRunWorkflow,
    ActionExportReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodePosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    pub kind: WorkflowNodeKind,
    pub label: String,
    pub position: NodePosition,
    pub config: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub source_handle: Option<String>,
    pub target_handle: Option<String>,
    pub condition_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionSettings {
    pub timeout_secs: u64,
    pub max_loop_iterations: u32,
    pub stop_on_error: bool,
    pub authorized_targets: Vec<String>,
}

impl Default for ExecutionSettings {
    fn default() -> Self {
        Self {
            timeout_secs: 300,
            max_loop_iterations: 100,
            stop_on_error: true,
            authorized_targets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    pub variables: BTreeMap<String, Value>,
    pub execution_settings: ExecutionSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowRunStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStepLog {
    pub node_id: String,
    pub node_label: String,
    pub status: String,
    pub started_at: String,
    pub duration_ms: u64,
    pub output: Value,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowExecutionRecord {
    pub run_id: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub status: WorkflowRunStatus,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub steps: Vec<WorkflowStepLog>,
    pub error: Option<String>,
}
