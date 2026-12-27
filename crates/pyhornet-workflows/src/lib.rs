use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::Utc;
use pyhornet_core::workflow::{
    ExecutionSettings, NodePosition, WorkflowDefinition, WorkflowEdge, WorkflowExecutionRecord,
    WorkflowNode, WorkflowNodeKind, WorkflowRunStatus, WorkflowStepLog, WORKFLOW_SCHEMA_VERSION,
};
use pyhornet_core::{PyHornetError, Result};
use serde_json::{json, Value};

/// Validate workflow graph structure, node IDs, edge references, and trigger presence.
pub fn validate_workflow(wf: &WorkflowDefinition) -> Result<()> {
    if wf.name.trim().is_empty() {
        return Err(PyHornetError::Workflow("workflow name cannot be empty".to_string()));
    }
    if wf.nodes.is_empty() {
        return Err(PyHornetError::Workflow("workflow must contain at least one node".to_string()));
    }
    let mut ids = HashSet::new();
    let mut has_trigger = false;
    for node in &wf.nodes {
        if !ids.insert(node.id.as_str()) {
            return Err(PyHornetError::Workflow(format!(
                "duplicate workflow node id '{}'",
                node.id
            )));
        }
        if is_trigger(&node.kind) {
            has_trigger = true;
        }
    }
    if !has_trigger {
        return Err(PyHornetError::Workflow(
            "workflow must include at least one trigger node".to_string(),
        ));
    }
    for edge in &wf.edges {
        if !ids.contains(edge.source.as_str()) || !ids.contains(edge.target.as_str()) {
            return Err(PyHornetError::Workflow(format!(
                "edge '{}' references unknown node ('{}' -> '{}')",
                edge.id, edge.source, edge.target
            )));
        }
    }
    Ok(())
}

pub fn is_trigger(kind: &WorkflowNodeKind) -> bool {
    matches!(
        kind,
        WorkflowNodeKind::TriggerAppStarted
            | WorkflowNodeKind::TriggerAppExited
            | WorkflowNodeKind::TriggerRuntimeAvailable
            | WorkflowNodeKind::TriggerProcessDetected
            | WorkflowNodeKind::TriggerFunctionExecuted
            | WorkflowNodeKind::TriggerBreakpointHit
            | WorkflowNodeKind::TriggerExceptionOccurred
            | WorkflowNodeKind::TriggerScheduledTime
            | WorkflowNodeKind::TriggerAfterDelay
            | WorkflowNodeKind::TriggerFileChanged
            | WorkflowNodeKind::TriggerManual
    )
}

/// Execute a validated workflow definition and return its structured [`WorkflowExecutionRecord`].
pub async fn execute_workflow(wf: &WorkflowDefinition) -> Result<WorkflowExecutionRecord> {
    validate_workflow(wf)?;
    if !wf.enabled {
        return Err(PyHornetError::Workflow(format!(
            "workflow '{}' is disabled",
            wf.name
        )));
    }

    let run_id = uuid::Uuid::new_v4().to_string();
    let started_at = Utc::now().to_rfc3339();
    let node_map: HashMap<&str, &WorkflowNode> =
        wf.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut outgoing: HashMap<&str, Vec<&WorkflowEdge>> = HashMap::new();
    for edge in &wf.edges {
        outgoing.entry(edge.source.as_str()).or_default().push(edge);
    }

    let mut vars = wf.variables.clone();
    let mut steps = Vec::new();
    let start_nodes: Vec<&str> = wf
        .nodes
        .iter()
        .filter(|n| is_trigger(&n.kind))
        .map(|n| n.id.as_str())
        .collect();

    let mut queue: Vec<&str> = start_nodes;
    let mut visit_counts: HashMap<&str, u32> = HashMap::new();
    let max_visits = wf.execution_settings.max_loop_iterations.max(1);
    let mut final_error: Option<String> = None;

    while let Some(node_id) = queue.pop() {
        let count = visit_counts.entry(node_id).or_insert(0);
        *count += 1;
        if *count > max_visits {
            final_error = Some(format!(
                "node '{node_id}' exceeded max loop iterations ({max_visits})"
            ));
            break;
        }

        let Some(node) = node_map.get(node_id).copied() else {
            continue;
        };

        let step_start = Instant::now();
        let step_ts = Utc::now().to_rfc3339();
        let outcome = run_single_node(node, &mut vars).await;

        match outcome {
            Ok((output, branch_filter)) => {
                steps.push(WorkflowStepLog {
                    node_id: node.id.clone(),
                    node_label: node.label.clone(),
                    status: "succeeded".to_string(),
                    started_at: step_ts,
                    duration_ms: step_start.elapsed().as_millis() as u64,
                    output,
                    error: None,
                });

                if let Some(edges) = outgoing.get(node_id) {
                    // Push in reverse so first outgoing edge runs first in LIFO stack order.
                    for edge in edges.iter().rev() {
                        if let Some(ref want) = branch_filter {
                            let edge_branch = edge
                                .condition_branch
                                .as_deref()
                                .or(edge.source_handle.as_deref())
                                .unwrap_or("true");
                            if !edge_branch.eq_ignore_ascii_case(want) {
                                continue;
                            }
                        }
                        queue.push(edge.target.as_str());
                    }
                }
            }
            Err(err) => {
                let err_msg = err.to_string();
                steps.push(WorkflowStepLog {
                    node_id: node.id.clone(),
                    node_label: node.label.clone(),
                    status: "failed".to_string(),
                    started_at: step_ts,
                    duration_ms: step_start.elapsed().as_millis() as u64,
                    output: Value::Null,
                    error: Some(err_msg.clone()),
                });
                if wf.execution_settings.stop_on_error {
                    final_error = Some(err_msg);
                    break;
                }
            }
        }
    }

    Ok(WorkflowExecutionRecord {
        run_id,
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        status: if final_error.is_some() {
            WorkflowRunStatus::Failed
        } else {
            WorkflowRunStatus::Succeeded
        },
        started_at,
        finished_at: Some(Utc::now().to_rfc3339()),
        steps,
        error: final_error,
    })
}

async fn run_single_node(
    node: &WorkflowNode,
    vars: &mut BTreeMap<String, Value>,
) -> Result<(Value, Option<String>)> {
    match node.kind {
        WorkflowNodeKind::ActionWait | WorkflowNodeKind::TriggerAfterDelay => {
            let ms = node
                .config
                .get("delay_ms")
                .and_then(|v| v.as_u64())
                .or_else(|| node.config.get("seconds").and_then(|v| v.as_u64()).map(|s| s * 1000))
                .unwrap_or(0)
                .min(60_000);
            if ms > 0 {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            Ok((json!({"waited_ms": ms}), None))
        }
        WorkflowNodeKind::ActionSetVariable => {
            let key = node
                .config
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("var")
                .to_string();
            let val = node.config.get("value").cloned().unwrap_or(Value::Null);
            vars.insert(key.clone(), val.clone());
            Ok((json!({"key": key, "value": val}), None))
        }
        WorkflowNodeKind::ActionCondition => {
            let var_name = node
                .config
                .get("variable")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let op = node
                .config
                .get("operator")
                .and_then(|v| v.as_str())
                .unwrap_or("truthy");
            let expected = node.config.get("expected");
            let actual = vars.get(var_name);

            let passed = match op {
                "equals" | "==" => actual == expected,
                "not_equals" | "!=" => actual != expected,
                "gt" | ">" => actual.and_then(|v| v.as_f64()) > expected.and_then(|v| v.as_f64()),
                "truthy" => match actual {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
                    Some(Value::String(s)) => !s.is_empty(),
                    Some(Value::Array(a)) => !a.is_empty(),
                    Some(Value::Null) | None => false,
                    Some(Value::Object(o)) => !o.is_empty(),
                },
                _ => false,
            };
            let branch = if passed { "true" } else { "false" }.to_string();
            Ok((json!({"evaluated": passed, "branch": branch}), Some(branch)))
        }
        WorkflowNodeKind::ActionLogMessage => {
            let msg = node
                .config
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok((json!({"logged": msg}), None))
        }
        WorkflowNodeKind::ActionCaptureSnapshot | WorkflowNodeKind::TriggerRuntimeAvailable => {
            let runtimes = pyhornet_runtime::discover_runtimes(&[]);
            let procs = pyhornet_process::scan_python_processes(&HashSet::new()).unwrap_or_default();
            let available = !runtimes.is_empty();
            vars.insert("runtime_available".to_string(), json!(available));
            vars.insert("python_process_count".to_string(), json!(procs.len()));
            Ok((
                json!({
                    "runtime_available": available,
                    "discovered_runtimes": runtimes.len(),
                    "python_processes": procs.len()
                }),
                None,
            ))
        }
        WorkflowNodeKind::ActionExecuteScript => {
            let source = node
                .config
                .get("source")
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| {
                    node.config
                        .get("script_path")
                        .and_then(|v| v.as_str())
                        .and_then(|p| fs::read_to_string(p).ok())
                })
                .ok_or_else(|| {
                    PyHornetError::Workflow("ActionExecuteScript requires 'source' or readable 'script_path'".to_string())
                })?;

            let interp = node
                .config
                .get("interpreter")
                .and_then(|v| v.as_str())
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    pyhornet_runtime::discover_runtimes(&[])
                        .into_iter()
                        .next()
                        .map(|r| std::path::PathBuf::from(r.executable_path))
                })
                .ok_or_else(|| PyHornetError::Runtime("no Python interpreter found".to_string()))?;

            let res = pyhornet_runtime::execute_script_source(&interp, None, &source, None, &BTreeMap::new())?;
            vars.insert("last_exit_code".to_string(), json!(res.exit_code));
            vars.insert("last_stdout".to_string(), json!(res.stdout));
            if res.exit_code != 0 {
                return Err(PyHornetError::Workflow(format!(
                    "script exited with code {}: {}",
                    res.exit_code,
                    res.stderr.trim()
                )));
            }
            Ok((serde_json::to_value(res)?, None))
        }
        WorkflowNodeKind::ActionExportReport => {
            let out_path = node
                .config
                .get("output_path")
                .and_then(|v| v.as_str())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::temp_dir().join(format!("pyhornet_report_{}.json", uuid::Uuid::new_v4()))
                });
            if let Some(parent) = Path::new(&out_path).parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&out_path, serde_json::to_string_pretty(&vars)?)?;
            Ok((json!({"exported_to": out_path.to_string_lossy()}), None))
        }
        _ => Ok((json!({"node": node.label, "status": "ok"}), None)),
    }
}

/// Return built-in starter workflow templates (including Startup Monitor from the spec).
pub fn default_templates() -> Vec<WorkflowDefinition> {
    let now = Utc::now().to_rfc3339();
    vec![WorkflowDefinition {
        schema_version: WORKFLOW_SCHEMA_VERSION,
        id: "template-startup-monitor".to_string(),
        name: "startup-monitor".to_string(),
        description: "Check Python runtime availability, run diagnostics, and capture snapshot".to_string(),
        enabled: true,
        created_at: now.clone(),
        updated_at: now,
        nodes: vec![
            WorkflowNode {
                id: "n-trigger".to_string(),
                kind: WorkflowNodeKind::TriggerManual,
                label: "Manual / App Started".to_string(),
                position: NodePosition { x: 80.0, y: 80.0 },
                config: json!({}),
            },
            WorkflowNode {
                id: "n-check".to_string(),
                kind: WorkflowNodeKind::ActionCaptureSnapshot,
                label: "Check Python Runtime".to_string(),
                position: NodePosition { x: 80.0, y: 200.0 },
                config: json!({}),
            },
            WorkflowNode {
                id: "n-cond".to_string(),
                kind: WorkflowNodeKind::ActionCondition,
                label: "Runtime Available?".to_string(),
                position: NodePosition { x: 80.0, y: 320.0 },
                config: json!({"variable": "runtime_available", "operator": "truthy"}),
            },
            WorkflowNode {
                id: "n-script".to_string(),
                kind: WorkflowNodeKind::ActionExecuteScript,
                label: "Run Runtime Diagnostic".to_string(),
                position: NodePosition { x: -80.0, y: 460.0 },
                config: json!({"source": "import platform, sys; print(platform.python_version(), sys.executable)"}),
            },
            WorkflowNode {
                id: "n-err".to_string(),
                kind: WorkflowNodeKind::ActionLogMessage,
                label: "Log Runtime Missing".to_string(),
                position: NodePosition { x: 240.0, y: 460.0 },
                config: json!({"message": "No Python runtime detected"}),
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e1".to_string(),
                source: "n-trigger".to_string(),
                target: "n-check".to_string(),
                source_handle: None,
                target_handle: None,
                condition_branch: None,
            },
            WorkflowEdge {
                id: "e2".to_string(),
                source: "n-check".to_string(),
                target: "n-cond".to_string(),
                source_handle: None,
                target_handle: None,
                condition_branch: None,
            },
            WorkflowEdge {
                id: "e3".to_string(),
                source: "n-cond".to_string(),
                target: "n-script".to_string(),
                source_handle: Some("true".to_string()),
                target_handle: None,
                condition_branch: Some("true".to_string()),
            },
            WorkflowEdge {
                id: "e4".to_string(),
                source: "n-cond".to_string(),
                target: "n-err".to_string(),
                source_handle: Some("false".to_string()),
                target_handle: None,
                condition_branch: Some("false".to_string()),
            },
        ],
        variables: BTreeMap::new(),
        execution_settings: ExecutionSettings::default(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn executes_conditional_branching_workflow() {
        let now = Utc::now().to_rfc3339();
        let wf = WorkflowDefinition {
            schema_version: WORKFLOW_SCHEMA_VERSION,
            id: "wf-branch-test".to_string(),
            name: "branch-test".to_string(),
            description: "Verify true/false branching".to_string(),
            enabled: true,
            created_at: now.clone(),
            updated_at: now,
            nodes: vec![
                WorkflowNode {
                    id: "t".to_string(),
                    kind: WorkflowNodeKind::TriggerManual,
                    label: "Start".to_string(),
                    position: NodePosition { x: 0.0, y: 0.0 },
                    config: json!({}),
                },
                WorkflowNode {
                    id: "set".to_string(),
                    kind: WorkflowNodeKind::ActionSetVariable,
                    label: "Set flag".to_string(),
                    position: NodePosition { x: 0.0, y: 100.0 },
                    config: json!({"key": "ready", "value": true}),
                },
                WorkflowNode {
                    id: "cond".to_string(),
                    kind: WorkflowNodeKind::ActionCondition,
                    label: "Check flag".to_string(),
                    position: NodePosition { x: 0.0, y: 200.0 },
                    config: json!({"variable": "ready", "operator": "truthy"}),
                },
                WorkflowNode {
                    id: "yes".to_string(),
                    kind: WorkflowNodeKind::ActionLogMessage,
                    label: "Yes path".to_string(),
                    position: NodePosition { x: -100.0, y: 300.0 },
                    config: json!({"message": "took yes"}),
                },
                WorkflowNode {
                    id: "no".to_string(),
                    kind: WorkflowNodeKind::ActionLogMessage,
                    label: "No path".to_string(),
                    position: NodePosition { x: 100.0, y: 300.0 },
                    config: json!({"message": "took no"}),
                },
            ],
            edges: vec![
                WorkflowEdge {
                    id: "e1".into(),
                    source: "t".into(),
                    target: "set".into(),
                    source_handle: None,
                    target_handle: None,
                    condition_branch: None,
                },
                WorkflowEdge {
                    id: "e2".into(),
                    source: "set".into(),
                    target: "cond".into(),
                    source_handle: None,
                    target_handle: None,
                    condition_branch: None,
                },
                WorkflowEdge {
                    id: "e3".into(),
                    source: "cond".into(),
                    target: "yes".into(),
                    source_handle: Some("true".into()),
                    target_handle: None,
                    condition_branch: Some("true".into()),
                },
                WorkflowEdge {
                    id: "e4".into(),
                    source: "cond".into(),
                    target: "no".into(),
                    source_handle: Some("false".into()),
                    target_handle: None,
                    condition_branch: Some("false".into()),
                },
            ],
            variables: BTreeMap::new(),
            execution_settings: ExecutionSettings::default(),
        };

        let record = execute_workflow(&wf).await.unwrap();
        assert_eq!(record.status, WorkflowRunStatus::Succeeded);
        let ran: Vec<&str> = record.steps.iter().map(|s| s.node_id.as_str()).collect();
        assert_eq!(ran, vec!["t", "set", "cond", "yes"]);
    }
}
