use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventCategory {
    AppLifecycle,
    FunctionExecution,
    Import,
    Exception,
    ThreadCreate,
    ThreadExit,
    FileOp,
    NetworkOp,
    Warning,
    GarbageCollection,
    Debugger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSeverity {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeEvent {
    pub id: String,
    pub timestamp: String,
    pub category: EventCategory,
    pub severity: EventSeverity,
    pub pid: u32,
    pub thread_id: u64,
    pub module: Option<String>,
    pub function: Option<String>,
    pub source_file: Option<String>,
    pub source_line: Option<u32>,
    pub message: String,
    pub metadata: Value,
}
