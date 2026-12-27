use crate::auth::DebugAuthorizationStatus;
use crate::process::{Architecture, ProcessDetail};
use crate::scanner::FileDetectionReport;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentationLevel {
    Basic,
    Standard,
    Detailed,
    Deep,
}

impl InstrumentationLevel {
    pub fn performance_impact(&self) -> &'static str {
        match self {
            InstrumentationLevel::Basic => "Minimal overhead (breakpoints & exceptions only)",
            InstrumentationLevel::Standard => "Low overhead (function calls, returns, imports)",
            InstrumentationLevel::Detailed => "Moderate overhead (arguments & variable snapshots)",
            InstrumentationLevel::Deep => "High overhead (deep runtime & audit hook collection)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugTargetKind {
    PythonScript,
    PythonExecutable,
    PyInstallerApp,
    PackagedPythonApp,
    EmbeddedPythonExecutable,
    UnsupportedExecutable,
}

impl DebugTargetKind {
    pub fn label(self) -> &'static str {
        match self {
            DebugTargetKind::PythonScript => "Python Script",
            DebugTargetKind::PythonExecutable => "Python Executable / Launcher",
            DebugTargetKind::PyInstallerApp => "PyInstaller Application",
            DebugTargetKind::PackagedPythonApp => "Packaged Python Application",
            DebugTargetKind::EmbeddedPythonExecutable => "Embedded Python Runtime Executable",
            DebugTargetKind::UnsupportedExecutable => "Unsupported / Non-Python Executable",
        }
    }

    pub fn is_supported(self) -> bool {
        !matches!(self, DebugTargetKind::UnsupportedExecutable)
    }
}

impl fmt::Display for DebugTargetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugMode {
    Auto,
    FullDap,
    LaunchMonitor,
    RuntimeInspect,
    Unsupported,
}

impl fmt::Display for DebugMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DebugMode::Auto => write!(f, "Auto"),
            DebugMode::FullDap => write!(f, "Full Python DAP"),
            DebugMode::LaunchMonitor => write!(f, "Launch & Monitor"),
            DebugMode::RuntimeInspect => write!(f, "Runtime Attachment"),
            DebugMode::Unsupported => write!(f, "Unsupported"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugCapabilities {
    pub can_launch_debug: bool,
    pub can_attach: bool,
    pub breakpoints: bool,
    pub stepping: bool,
    pub pause_resume: bool,
    pub call_stack: bool,
    pub locals_globals: bool,
    pub variable_modification: bool,
    pub expression_eval: bool,
    pub exception_reporting: bool,
    pub source_navigation: bool,
    pub runtime_info: bool,
    pub execution_output: bool,
    pub unavailable_reasons: BTreeMap<String, String>,
}

impl DebugCapabilities {
    pub fn full_dap() -> Self {
        Self {
            can_launch_debug: true,
            can_attach: true,
            breakpoints: true,
            stepping: true,
            pause_resume: true,
            call_stack: true,
            locals_globals: true,
            variable_modification: true,
            expression_eval: true,
            exception_reporting: true,
            source_navigation: true,
            runtime_info: true,
            execution_output: true,
            unavailable_reasons: BTreeMap::new(),
        }
    }

    pub fn packaged_launch() -> Self {
        let mut unavailable = BTreeMap::new();
        let dap_note =
            "Packaged executable runs its bundled runtime directly; source-level DAP stepping requires launching a .py script or exposing a DAP adapter."
                .to_string();
        unavailable.insert("breakpoints".to_string(), dap_note.clone());
        unavailable.insert("stepping".to_string(), dap_note.clone());
        unavailable.insert("call_stack".to_string(), dap_note.clone());
        unavailable.insert("locals_globals".to_string(), dap_note.clone());
        unavailable.insert("variable_modification".to_string(), dap_note.clone());
        unavailable.insert("expression_eval".to_string(), dap_note.clone());
        unavailable.insert("source_navigation".to_string(), dap_note);
        Self {
            can_launch_debug: true,
            can_attach: true,
            breakpoints: false,
            stepping: false,
            pause_resume: false,
            call_stack: false,
            locals_globals: false,
            variable_modification: false,
            expression_eval: false,
            exception_reporting: true,
            source_navigation: false,
            runtime_info: true,
            execution_output: true,
            unavailable_reasons: unavailable,
        }
    }

    pub fn attached_runtime(has_eval_bridge: bool) -> Self {
        let mut unavailable = BTreeMap::new();
        let dap_note =
            "Live source breakpoints and single-stepping require a DAP-instrumented launch session."
                .to_string();
        unavailable.insert("breakpoints".to_string(), dap_note.clone());
        unavailable.insert("stepping".to_string(), dap_note.clone());
        unavailable.insert("pause_resume".to_string(), dap_note.clone());
        unavailable.insert("call_stack".to_string(), dap_note.clone());
        unavailable.insert("locals_globals".to_string(), dap_note.clone());
        unavailable.insert("variable_modification".to_string(), dap_note.clone());
        unavailable.insert("source_navigation".to_string(), dap_note);
        if !has_eval_bridge {
            unavailable.insert(
                "expression_eval".to_string(),
                "Live REPL evaluation requires pyhornet_agent running in the target process."
                    .to_string(),
            );
            unavailable.insert(
                "execution_output".to_string(),
                "Stdout/stderr capture is only available for applications launched by PyHornet."
                    .to_string(),
            );
        }
        Self {
            can_launch_debug: false,
            can_attach: true,
            breakpoints: false,
            stepping: false,
            pause_resume: false,
            call_stack: false,
            locals_globals: false,
            variable_modification: false,
            expression_eval: has_eval_bridge,
            exception_reporting: has_eval_bridge,
            source_navigation: false,
            runtime_info: true,
            execution_output: has_eval_bridge,
            unavailable_reasons: unavailable,
        }
    }

    pub fn unsupported(reason: impl Into<String>) -> Self {
        let r = reason.into();
        let mut unavailable = BTreeMap::new();
        for key in [
            "launch",
            "attach",
            "breakpoints",
            "stepping",
            "pause_resume",
            "call_stack",
            "locals_globals",
            "variable_modification",
            "expression_eval",
            "exception_reporting",
            "source_navigation",
            "runtime_info",
            "execution_output",
        ] {
            unavailable.insert(key.to_string(), r.clone());
        }
        Self {
            can_launch_debug: false,
            can_attach: false,
            breakpoints: false,
            stepping: false,
            pause_resume: false,
            call_stack: false,
            locals_globals: false,
            variable_modification: false,
            expression_eval: false,
            exception_reporting: false,
            source_navigation: false,
            runtime_info: false,
            execution_output: false,
            unavailable_reasons: unavailable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInspectionReport {
    pub path: String,
    pub file_name: String,
    pub target_kind: DebugTargetKind,
    pub target_kind_label: String,
    pub supported: bool,
    pub recommended_mode: DebugMode,
    pub available_modes: Vec<DebugMode>,
    pub requires_interpreter: bool,
    pub detected_python_version: Option<String>,
    pub architecture: Architecture,
    pub default_working_dir: Option<String>,
    pub capabilities: DebugCapabilities,
    pub scanner_report: FileDetectionReport,
    pub summary: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakpointSpec {
    pub file: String,
    pub line: u32,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
    pub log_message: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionBreakpoint {
    pub name: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugLaunchConfig {
    pub target_path: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub env_vars: BTreeMap<String, String>,
    pub interpreter_path: Option<String>,
    pub mode: DebugMode,
    pub instrumentation: InstrumentationLevel,
    pub stop_on_entry: bool,
    pub break_on_exceptions: bool,
    #[serde(default)]
    pub use_external_console: bool,
    pub breakpoints: Vec<BreakpointSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDebugTarget {
    pub id: String,
    pub name: String,
    pub target_path: String,
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub env_vars: BTreeMap<String, String>,
    pub interpreter_path: Option<String>,
    pub mode: DebugMode,
    pub instrumentation: InstrumentationLevel,
    pub pinned: bool,
    pub last_used_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugOutputLine {
    pub stream: String,
    pub text: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugExceptionInfo {
    pub exc_type: String,
    pub message: String,
    pub traceback: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackFrameInfo {
    pub id: i64,
    pub name: String,
    pub module: Option<String>,
    pub file: Option<String>,
    pub line: u32,
    pub column: u32,
    pub thread_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableNode {
    pub name: String,
    pub value: String,
    pub var_type: String,
    pub object_id: Option<String>,
    pub scope: String,
    pub parent_variables_reference: i64,
    pub variables_reference: i64,
    pub expandable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DebugSessionStatus {
    Starting,
    Running,
    Paused,
    Stopped,
    Terminated,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugSessionInfo {
    pub session_id: String,
    pub target_path: String,
    pub target_kind: DebugTargetKind,
    pub script_path: String,
    pub interpreter_path: String,
    pub pid: Option<u32>,
    pub dap_port: u16,
    pub adapter_backend: String,
    pub mode: DebugMode,
    pub instrumentation: InstrumentationLevel,
    pub launch_args: Vec<String>,
    pub working_dir: Option<String>,
    pub authorization: DebugAuthorizationStatus,
    pub capabilities: DebugCapabilities,
    pub status: DebugSessionStatus,
    pub stop_reason: Option<String>,
    pub active_thread_id: Option<i64>,
    pub exit_code: Option<i32>,
    pub attached: bool,
    pub started_at: String,
    pub last_exception: Option<DebugExceptionInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebugSessionSnapshot {
    pub info: DebugSessionInfo,
    pub output: Vec<DebugOutputLine>,
    pub total_output_count: usize,
    pub exceptions: Vec<DebugExceptionInfo>,
    pub process_detail: Option<ProcessDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluateResult {
    pub result: String,
    pub var_type: Option<String>,
    pub variables_reference: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableModificationResult {
    pub succeeded: bool,
    pub new_value: String,
    pub var_type: Option<String>,
    pub error: Option<String>,
}
