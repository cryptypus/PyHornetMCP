use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionStat {
    pub function_name: String,
    pub module: String,
    pub file: String,
    pub line: u32,
    pub call_count: u64,
    pub total_time_ms: f64,
    pub self_time_ms: f64,
    pub avg_time_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleStat {
    pub module: String,
    pub call_count: u64,
    pub total_time_ms: f64,
    pub self_time_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadStat {
    pub thread_id: u64,
    pub thread_name: String,
    pub call_count: u64,
    pub total_time_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlameNode {
    pub name: String,
    pub value_ms: f64,
    pub calls: u64,
    pub children: Vec<FlameNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceSample {
    pub timestamp_ms: u64,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileSession {
    pub id: String,
    pub name: String,
    pub script_path: String,
    pub interpreter_path: String,
    pub started_at: String,
    pub duration_ms: f64,
    pub peak_memory_bytes: u64,
    pub functions: Vec<FunctionStat>,
    pub modules: Vec<ModuleStat>,
    pub threads: Vec<ThreadStat>,
    pub flame_root: Option<FlameNode>,
    pub samples: Vec<ResourceSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionDiff {
    pub function_name: String,
    pub module: String,
    pub baseline_total_ms: f64,
    pub candidate_total_ms: f64,
    pub delta_ms: f64,
    pub delta_percent: f64,
    pub baseline_calls: u64,
    pub candidate_calls: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDiff {
    pub baseline_id: String,
    pub candidate_id: String,
    pub duration_delta_ms: f64,
    pub memory_delta_bytes: i64,
    pub function_diffs: Vec<FunctionDiff>,
}
