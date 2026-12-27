//! Unified Debug Engine shared between PyHornet CLI and PyHornet Studio.
//!
//! Handles executable/script inspection, `--debuggable`-authorized launch debugging
//! (both Python scripts via non-blocking DAP and packaged Python executables via direct launch),
//! and runtime attachment to already-running `--debuggable` Python processes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use pyhornet_core::auth::DebugAuthorizationStatus;
use pyhornet_core::debugger::{
    BreakpointSpec, DebugCapabilities, DebugExceptionInfo, DebugLaunchConfig, DebugMode,
    DebugOutputLine, DebugSessionInfo, DebugSessionSnapshot, DebugSessionStatus, DebugTargetKind,
    EvaluateResult, InstrumentationLevel, SavedDebugTarget, StackFrameInfo, TargetInspectionReport,
    VariableModificationResult, VariableNode,
};
use pyhornet_core::process::{ProcessDetail, ProcessInfo};
use pyhornet_core::{PyHornetError, Result};
use pyhornet_injector::LiveAttachment;
use pyhornet_storage::Storage;
use serde_json::{json, Value};

use crate::{
    console_command, locate_python_agent_dir, push_output_line, spawn_line_reader,
    ManagedDebugSession, OutputRing,
};

const PERSISTED_SESSIONS_KEY: &str = "active_debug_sessions_v1";

enum SessionBackend {
    Dap(Box<ManagedDebugSession>),
    MonitoredProcess {
        info: DebugSessionInfo,
        child: Child,
        output: Arc<Mutex<OutputRing>>,
        exceptions: Arc<Mutex<Vec<DebugExceptionInfo>>>,
    },
    Attached {
        info: DebugSessionInfo,
        attachment: Option<LiveAttachment>,
        output: Arc<Mutex<OutputRing>>,
        exceptions: Arc<Mutex<Vec<DebugExceptionInfo>>>,
    },
}

impl SessionBackend {
    fn info(&self) -> &DebugSessionInfo {
        match self {
            SessionBackend::Dap(s) => &s.info,
            SessionBackend::MonitoredProcess { info, .. } => info,
            SessionBackend::Attached { info, .. } => info,
        }
    }

    fn output_since(&self, since_count: usize) -> (Vec<DebugOutputLine>, usize) {
        match self {
            SessionBackend::Dap(s) => s.output_since(since_count),
            SessionBackend::MonitoredProcess { output, .. }
            | SessionBackend::Attached { output, .. } => output
                .lock()
                .map(|g| g.since(since_count))
                .unwrap_or_default(),
        }
    }

    fn exceptions(&self) -> Vec<DebugExceptionInfo> {
        match self {
            SessionBackend::Dap(s) => s.exceptions(),
            SessionBackend::MonitoredProcess { exceptions, .. }
            | SessionBackend::Attached { exceptions, .. } => {
                exceptions.lock().map(|g| g.clone()).unwrap_or_default()
            }
        }
    }

    fn refresh(&mut self) {
        match self {
            SessionBackend::Dap(s) => s.refresh_state(),
            SessionBackend::MonitoredProcess {
                info,
                child,
                exceptions,
                ..
            } => {
                if let Ok(Some(status)) = child.try_wait() {
                    info.exit_code = status.code();
                    if !matches!(
                        info.status,
                        DebugSessionStatus::Stopped | DebugSessionStatus::Terminated
                    ) {
                        info.status = DebugSessionStatus::Terminated;
                        info.stop_reason = Some(format!(
                            "exited ({})",
                            status
                                .code()
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "unknown".to_string())
                        ));
                    }
                }
                if let Ok(eg) = exceptions.lock()
                    && let Some(last) = eg.last()
                {
                    info.last_exception = Some(last.clone());
                }
            }
            SessionBackend::Attached { info, .. } => {
                if let Some(pid) = info.pid
                    && !pyhornet_process::is_process_alive(pid)
                    && !matches!(
                        info.status,
                        DebugSessionStatus::Stopped | DebugSessionStatus::Terminated
                    )
                {
                    info.status = DebugSessionStatus::Terminated;
                    info.stop_reason = Some("target process terminated".to_string());
                }
            }
        }
    }

    fn stop_or_detach(self, terminate_if_launched: bool) -> Result<()> {
        match self {
            SessionBackend::Dap(s) => s.stop(),
            SessionBackend::MonitoredProcess { mut child, .. } => {
                if terminate_if_launched {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Ok(())
            }
            SessionBackend::Attached { attachment, .. } => {
                if let Some(att) = attachment {
                    let _ = att.detach();
                }
                Ok(())
            }
        }
    }
}

/// Thread-safe unified debugging & runtime attachment backend shared by CLI and Studio.
pub struct DebugService {
    storage: Storage,
    sessions: Mutex<HashMap<String, SessionBackend>>,
    active_session_id: Mutex<Option<String>>,
}

impl DebugService {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            sessions: Mutex::new(HashMap::new()),
            active_session_id: Mutex::new(None),
        }
    }

    pub fn inspect_target(&self, path: &Path) -> Result<TargetInspectionReport> {
        pyhornet_scanner::inspect_debug_target(path)
    }

    pub fn list_processes(&self) -> Result<Vec<ProcessInfo>> {
        let managed = self.active_managed_pids();
        pyhornet_process::scan_python_processes_cached(
            &managed,
            std::time::Duration::from_millis(1200),
        )
    }

    pub fn list_processes_fresh(&self) -> Result<Vec<ProcessInfo>> {
        pyhornet_process::invalidate_process_cache();
        let managed = self.active_managed_pids();
        pyhornet_process::scan_python_processes(&managed)
    }

    pub fn inspect_process(&self, pid: u32) -> Result<ProcessDetail> {
        let managed = self.active_managed_pids();
        pyhornet_process::get_process_detail(pid, managed.contains(&pid))
    }

    /// Launch a Python script, Python executable, or supported packaged Python `.exe` for debugging.
    pub fn launch(&self, config: DebugLaunchConfig) -> Result<DebugSessionInfo> {
        let raw_target = PathBuf::from(config.target_path.trim());
        let inspection = pyhornet_scanner::inspect_debug_target(&raw_target)?;

        if !inspection.supported {
            return Err(PyHornetError::Debugger(inspection.summary));
        }

        let target_path = absolutize_clean(&raw_target);

        let working_dir = config
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| absolutize_clean(Path::new(s)))
            .or_else(|| target_path.parent().map(Path::to_path_buf));

        if let Some(ref cwd) = working_dir
            && !cwd.is_dir()
        {
            return Err(PyHornetError::InvalidPath {
                path: cwd.clone(),
                reason: "working directory does not exist".to_string(),
            });
        }

        let effective_mode = match config.mode {
            DebugMode::Auto => inspection.recommended_mode,
            other => other,
        };

        let backend = match (inspection.target_kind, effective_mode) {
            (DebugTargetKind::PythonScript, DebugMode::FullDap) => {
                let interpreter = resolve_interpreter(config.interpreter_path.as_deref())?;
                let agent_dir = locate_python_agent_dir().ok_or_else(|| {
                    PyHornetError::Debugger(
                        "Unable to locate PyHornet python-agent directory".to_string(),
                    )
                })?;

                let mut sess = ManagedDebugSession::launch_extended(
                    &interpreter,
                    &agent_dir,
                    &target_path,
                    &config.args,
                    working_dir.as_deref(),
                    config.instrumentation,
                    config.stop_on_entry,
                    config.break_on_exceptions,
                    config.use_external_console,
                    &config.env_vars,
                    DebugTargetKind::PythonScript,
                )?;
                apply_breakpoints_and_start(
                    &mut sess,
                    &target_path,
                    &config.breakpoints,
                    config.stop_on_entry,
                )?;
                SessionBackend::Dap(Box::new(sess))
            }
            (DebugTargetKind::PythonExecutable, DebugMode::FullDap) => {
                if let Some((script_idx, script_file)) =
                    find_script_arg(&config.args, working_dir.as_deref())
                {
                    let agent_dir = locate_python_agent_dir().ok_or_else(|| {
                        PyHornetError::Debugger(
                            "Unable to locate PyHornet python-agent directory".to_string(),
                        )
                    })?;
                    let mut forwarded_args = config.args.clone();
                    forwarded_args.remove(script_idx);

                    let mut sess = ManagedDebugSession::launch_extended(
                        &target_path,
                        &agent_dir,
                        &script_file,
                        &forwarded_args,
                        working_dir.as_deref(),
                        config.instrumentation,
                        config.stop_on_entry,
                        config.break_on_exceptions,
                        config.use_external_console,
                        &config.env_vars,
                        DebugTargetKind::PythonExecutable,
                    )?;
                    sess.info.target_path = target_path.to_string_lossy().into_owned();
                    apply_breakpoints_and_start(
                        &mut sess,
                        &script_file,
                        &config.breakpoints,
                        config.stop_on_entry,
                    )?;
                    SessionBackend::Dap(Box::new(sess))
                } else {
                    spawn_monitored_process(
                        &target_path,
                        &config,
                        working_dir.as_deref(),
                        inspection.target_kind,
                        None,
                    )?
                }
            }
            (DebugTargetKind::PythonScript, _) => {
                let interpreter = resolve_interpreter(config.interpreter_path.as_deref())?;
                spawn_monitored_process(
                    &target_path,
                    &config,
                    working_dir.as_deref(),
                    inspection.target_kind,
                    Some(&interpreter),
                )?
            }
            (DebugTargetKind::PackagedPythonApp, _) if inspection.requires_interpreter => {
                let interpreter = resolve_interpreter(config.interpreter_path.as_deref())?;
                spawn_monitored_process(
                    &target_path,
                    &config,
                    working_dir.as_deref(),
                    inspection.target_kind,
                    Some(&interpreter),
                )?
            }
            (
                DebugTargetKind::PyInstallerApp
                | DebugTargetKind::PackagedPythonApp
                | DebugTargetKind::EmbeddedPythonExecutable
                | DebugTargetKind::PythonExecutable,
                _,
            ) => spawn_monitored_process(
                &target_path,
                &config,
                working_dir.as_deref(),
                inspection.target_kind,
                None,
            )?,
            (DebugTargetKind::UnsupportedExecutable, _) => {
                return Err(PyHornetError::Debugger(inspection.summary));
            }
        };

        let info = backend.info().clone();
        self.register_session(backend)?;
        Ok(info)
    }

    /// Attach to an already-running accessible Python process.
    pub fn attach(&self, pid: u32) -> Result<DebugSessionInfo> {
        if !pyhornet_process::is_process_alive(pid) {
            return Err(PyHornetError::ProcessNotFound(pid));
        }

        let detail = pyhornet_process::get_process_detail(pid, false)?;
        if !detail.process.attachment_compatible {
            return Err(PyHornetError::Debugger(format!(
                "PID {pid} ({}) does not host a detectable Python runtime.",
                detail.process.base_name
            )));
        }

        let live_att = LiveAttachment::connect(pid).ok();
        let has_eval = live_att
            .as_ref()
            .map(LiveAttachment::has_eval_bridge)
            .unwrap_or(false);

        let target_kind = if detail
            .process
            .runtime_type
            .to_ascii_lowercase()
            .contains("pyinstaller")
        {
            DebugTargetKind::PyInstallerApp
        } else if detail.process.is_embedded {
            DebugTargetKind::EmbeddedPythonExecutable
        } else {
            DebugTargetKind::PythonExecutable
        };

        let output = Arc::new(Mutex::new(OutputRing::default()));
        let exceptions = Arc::new(Mutex::new(Vec::new()));
        push_output_line(
            &output,
            "debug",
            format!(
                "Attached to PID {pid} ({}) — Python {} [{}]{}",
                detail.process.base_name,
                detail.process.python_version,
                detail.process.runtime_type,
                if has_eval {
                    " · live eval bridge active"
                } else {
                    ""
                }
            ),
        );

        let info = DebugSessionInfo {
            session_id: uuid::Uuid::new_v4().to_string(),
            target_path: detail.process.executable_path.clone(),
            target_kind,
            script_path: detail
                .process
                .command_line_args
                .iter()
                .skip(1)
                .find(|a| {
                    let l = a.to_ascii_lowercase();
                    l.ends_with(".py") || l.ends_with(".pyw")
                })
                .cloned()
                .unwrap_or_default(),
            interpreter_path: detail.process.executable_path.clone(),
            pid: Some(pid),
            dap_port: live_att.as_ref().map(|a| a.info.port).unwrap_or(0),
            adapter_backend: if has_eval {
                "pyhornet-attach-eval".to_string()
            } else {
                "pyhornet-runtime-attach".to_string()
            },
            mode: DebugMode::RuntimeInspect,
            instrumentation: InstrumentationLevel::Basic,
            launch_args: detail
                .process
                .command_line_args
                .iter()
                .skip(1)
                .cloned()
                .collect(),
            working_dir: None,
            authorization: DebugAuthorizationStatus::Debuggable,
            capabilities: DebugCapabilities::attached_runtime(has_eval),
            status: DebugSessionStatus::Running,
            stop_reason: None,
            active_thread_id: None,
            exit_code: None,
            attached: true,
            started_at: Utc::now().to_rfc3339(),
            last_exception: None,
        };

        let backend = SessionBackend::Attached {
            info: info.clone(),
            attachment: live_att,
            output,
            exceptions,
        };
        self.register_session(backend)?;
        Ok(info)
    }

    pub fn list_sessions(&self) -> Result<Vec<DebugSessionInfo>> {
        let mut live_list = Vec::new();
        let mut live_ids = HashSet::new();
        {
            let mut guard = self.lock_sessions()?;
            for sess in guard.values_mut() {
                sess.refresh();
                let info = sess.info().clone();
                live_ids.insert(info.session_id.clone());
                live_list.push(info);
            }
        }

        let mut persisted = self.load_persisted_sessions();
        let mut changed = false;
        persisted.retain(|s| {
            if live_ids.contains(&s.session_id) {
                return true;
            }
            let alive = s.pid.map(pyhornet_process::is_process_alive).unwrap_or(false);
            if !alive {
                changed = true;
            }
            alive
        });
        if changed {
            self.save_persisted_sessions(&persisted);
        }

        for ps in persisted {
            if !live_ids.contains(&ps.session_id) {
                live_list.push(ps);
            }
        }

        live_list.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        Ok(live_list)
    }

    /// Return full live snapshot for CLI or initial view.
    pub fn get_snapshot(&self, session_id: Option<&str>) -> Result<DebugSessionSnapshot> {
        self.get_snapshot_incremental(session_id, 0, true)
    }

    /// Optimized snapshot for Studio polling: only transfers output lines added after `output_since`
    /// and skips heavy Win32 DLL/thread enumeration unless `include_process_detail` is requested.
    pub fn get_snapshot_incremental(
        &self,
        session_id: Option<&str>,
        output_since: usize,
        include_process_detail: bool,
    ) -> Result<DebugSessionSnapshot> {
        let id = self.resolve_session_id(session_id)?;
        let (info, output, total_output_count, exceptions) = {
            let mut guard = self.lock_sessions()?;
            let sess = guard
                .get_mut(&id)
                .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
            sess.refresh();
            let info = sess.info().clone();
            let (output, total_output_count) = sess.output_since(output_since);
            let exceptions = sess.exceptions();
            (info, output, total_output_count, exceptions)
        };
        let process_detail = if include_process_detail {
            info.pid
                .and_then(|pid| pyhornet_process::get_process_detail(pid, !info.attached).ok())
        } else {
            None
        };
        Ok(DebugSessionSnapshot {
            info,
            output,
            total_output_count,
            exceptions,
            process_detail,
        })
    }

    pub fn set_breakpoints(
        &self,
        session_id: Option<&str>,
        file: &Path,
        bps: &[BreakpointSpec],
    ) -> Result<Value> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.set_breakpoints(file, bps),
            _ => Err(PyHornetError::Debugger(
                "Source breakpoints are only supported in Full Python DAP sessions.".to_string(),
            )),
        }
    }

    /// Resume execution immediately without blocking the UI waiting for the next breakpoint.
    pub fn continue_execution(&self, session_id: Option<&str>) -> Result<DebugSessionInfo> {
        self.with_dap_control(session_id, |d| {
            d.continue_execution()?;
            // Brief non-blocking grace window so an instant breakpoint/exit shows right away,
            // while long-running apps return `Running` in <= 40ms with zero freeze!
            let _ = d.wait_until_stopped_timeout(Duration::from_millis(40));
            Ok(())
        })
    }

    /// Request a pause immediately without freezing if the target is currently blocked in I/O.
    pub fn pause(&self, session_id: Option<&str>) -> Result<DebugSessionInfo> {
        self.with_dap_control(session_id, |d| {
            d.pause()?;
            let _ = d.wait_until_stopped_timeout(Duration::from_millis(120));
            Ok(())
        })
    }

    pub fn step_over(&self, session_id: Option<&str>) -> Result<DebugSessionInfo> {
        self.with_dap_control(session_id, |d| {
            d.step_over()?;
            let _ = d.wait_until_stopped_timeout(Duration::from_millis(350));
            Ok(())
        })
    }

    pub fn step_into(&self, session_id: Option<&str>) -> Result<DebugSessionInfo> {
        self.with_dap_control(session_id, |d| {
            d.step_into()?;
            let _ = d.wait_until_stopped_timeout(Duration::from_millis(350));
            Ok(())
        })
    }

    pub fn step_out(&self, session_id: Option<&str>) -> Result<DebugSessionInfo> {
        self.with_dap_control(session_id, |d| {
            d.step_out()?;
            let _ = d.wait_until_stopped_timeout(Duration::from_millis(350));
            Ok(())
        })
    }

    pub fn stack_trace(&self, session_id: Option<&str>) -> Result<Vec<StackFrameInfo>> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.stack_trace(),
            _ => Ok(Vec::new()),
        }
    }

    pub fn variables_for_frame(
        &self,
        session_id: Option<&str>,
        frame_id: i64,
    ) -> Result<Vec<VariableNode>> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.variables_for_frame(frame_id),
            _ => Ok(Vec::new()),
        }
    }

    pub fn expand_variables(
        &self,
        session_id: Option<&str>,
        variables_reference: i64,
        scope: &str,
    ) -> Result<Vec<VariableNode>> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.expand_variables(variables_reference, scope),
            _ => Ok(Vec::new()),
        }
    }

    pub fn set_variable(
        &self,
        session_id: Option<&str>,
        variables_reference: i64,
        name: &str,
        value_expr: &str,
    ) -> Result<VariableModificationResult> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.set_variable(variables_reference, name, value_expr),
            _ => Err(PyHornetError::Debugger(
                "Variable modification requires an active Full Python DAP session.".to_string(),
            )),
        }
    }

    pub fn evaluate(
        &self,
        session_id: Option<&str>,
        expression: &str,
        frame_id: i64,
    ) -> Result<EvaluateResult> {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => d.evaluate(expression, frame_id),
            SessionBackend::Attached {
                attachment, output, ..
            } => {
                if let Some(att) = attachment.as_mut()
                    && att.has_eval_bridge()
                {
                    let res = att.execute(expression, None, Some(10_000))?;
                    if !res.stdout.is_empty() {
                        push_output_line(output, "stdout", res.stdout.trim_end().to_string());
                    }
                    if !res.ok {
                        return Err(PyHornetError::Debugger(
                            res.exception_message
                                .or(res.traceback)
                                .unwrap_or_else(|| "Evaluation failed".to_string()),
                        ));
                    }
                    let text = res
                        .return_value
                        .unwrap_or_else(|| res.stdout.trim().to_string());
                    return Ok(EvaluateResult {
                        result: text,
                        var_type: None,
                        variables_reference: 0,
                    });
                }
                Err(PyHornetError::Debugger(
                    "Expression evaluation is unavailable in runtime-only attachment mode."
                        .to_string(),
                ))
            }
            SessionBackend::MonitoredProcess { .. } => Err(PyHornetError::Debugger(
                "Expression evaluation requires a Full Python DAP session or active eval bridge."
                    .to_string(),
            )),
        }
    }

    pub fn stop_or_detach(
        &self,
        session_id: Option<&str>,
        pid: Option<u32>,
        terminate_if_launched: bool,
    ) -> Result<bool> {
        let mut removed_any = false;
        let target_id = if let Some(sid) = session_id {
            Some(sid.to_string())
        } else if let Some(p) = pid {
            let guard = self.lock_sessions()?;
            guard
                .iter()
                .find(|(_, s)| s.info().pid == Some(p))
                .map(|(k, _)| k.clone())
        } else {
            self.active_session_id.lock().ok().and_then(|g| g.clone())
        };

        if let Some(id) = target_id {
            let removed = {
                let mut guard = self.lock_sessions()?;
                guard.remove(&id)
            };
            if let Some(sess) = removed {
                let _ = sess.stop_or_detach(terminate_if_launched);
                removed_any = true;
            }
            if let Ok(mut active) = self.active_session_id.lock()
                && active.as_deref() == Some(id.as_str())
            {
                *active = None;
            }
            self.remove_persisted_session(Some(&id), pid);
        } else if let Some(p) = pid {
            removed_any = self.remove_persisted_session(None, Some(p));
        }

        Ok(removed_any)
    }

    pub fn list_saved_targets(&self) -> Result<Vec<SavedDebugTarget>> {
        self.storage.list_debug_targets()
    }

    pub fn save_target(&self, mut target: SavedDebugTarget) -> Result<SavedDebugTarget> {
        if target.id.trim().is_empty() {
            target.id = format!("dbg-target-{}", uuid::Uuid::new_v4());
        }
        target.last_used_at = Utc::now().to_rfc3339();
        self.storage.save_debug_target(&target)?;
        Ok(target)
    }

    pub fn delete_saved_target(&self, id: &str) -> Result<bool> {
        self.storage.delete_debug_target(id)
    }

    fn with_dap_control<F>(&self, session_id: Option<&str>, op: F) -> Result<DebugSessionInfo>
    where
        F: FnOnce(&mut ManagedDebugSession) -> Result<()>,
    {
        let id = self.resolve_session_id(session_id)?;
        let mut guard = self.lock_sessions()?;
        let sess = guard
            .get_mut(&id)
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))?;
        match sess {
            SessionBackend::Dap(d) => {
                op(d)?;
                d.refresh_state();
                Ok(d.info.clone())
            }
            _ => Err(PyHornetError::Debugger(
                "Stepping and pause/continue controls require a Full Python DAP session."
                    .to_string(),
            )),
        }
    }

    fn lock_sessions(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, SessionBackend>>> {
        self.sessions
            .lock()
            .map_err(|_| PyHornetError::Debugger("debug session lock poisoned".to_string()))
    }

    fn resolve_session_id(&self, session_id: Option<&str>) -> Result<String> {
        if let Some(id) = session_id {
            return Ok(id.to_string());
        }
        self.active_session_id
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| PyHornetError::Debugger("No active debug session".to_string()))
    }

    fn active_managed_pids(&self) -> HashSet<u32> {
        let mut set = HashSet::new();
        if let Ok(guard) = self.sessions.lock() {
            for s in guard.values() {
                if let Some(pid) = s.info().pid {
                    set.insert(pid);
                }
            }
        }
        set
    }

    fn register_session(&self, backend: SessionBackend) -> Result<()> {
        let info = backend.info().clone();
        let id = info.session_id.clone();
        {
            let mut guard = self.lock_sessions()?;
            guard.insert(id.clone(), backend);
        }
        if let Ok(mut active) = self.active_session_id.lock() {
            *active = Some(id);
        }
        let mut persisted = self.load_persisted_sessions();
        persisted.retain(|s| s.session_id != info.session_id && s.pid != info.pid);
        persisted.push(info);
        self.save_persisted_sessions(&persisted);
        Ok(())
    }

    fn load_persisted_sessions(&self) -> Vec<DebugSessionInfo> {
        self.storage
            .get_json_setting(PERSISTED_SESSIONS_KEY)
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value::<Vec<DebugSessionInfo>>(v).ok())
            .unwrap_or_default()
    }

    fn save_persisted_sessions(&self, sessions: &[DebugSessionInfo]) {
        let _ = self
            .storage
            .save_json_setting(PERSISTED_SESSIONS_KEY, &json!(sessions));
    }

    fn remove_persisted_session(&self, session_id: Option<&str>, pid: Option<u32>) -> bool {
        let mut persisted = self.load_persisted_sessions();
        let before = persisted.len();
        persisted.retain(|s| {
            let match_id = session_id.is_some_and(|id| s.session_id == id);
            let match_pid = pid.is_some_and(|p| s.pid == Some(p));
            !(match_id || match_pid)
        });
        if persisted.len() != before {
            self.save_persisted_sessions(&persisted);
            true
        } else {
            false
        }
    }
}

fn absolutize_clean(path: &Path) -> PathBuf {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    });
    let s = abs.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        abs
    }
}

fn resolve_interpreter(explicit: Option<&str>) -> Result<PathBuf> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Ok(p);
            }
            return Err(PyHornetError::NotFound(p));
        }
    }
    pyhornet_runtime::discover_runtimes(&[])
        .into_iter()
        .next()
        .map(|r| PathBuf::from(r.executable_path))
        .ok_or_else(|| {
            PyHornetError::Runtime(
                "No Python interpreter discovered on this machine; specify an interpreter path."
                    .to_string(),
            )
        })
}

fn find_script_arg(args: &[String], working_dir: Option<&Path>) -> Option<(usize, PathBuf)> {
    for (idx, arg) in args.iter().enumerate() {
        if arg.starts_with('-') {
            continue;
        }
        let lower = arg.to_ascii_lowercase();
        if lower.ends_with(".py") || lower.ends_with(".pyw") {
            let p = PathBuf::from(arg);
            if p.is_file() {
                return Some((idx, p));
            }
            if let Some(cwd) = working_dir {
                let joined = cwd.join(arg);
                if joined.is_file() {
                    return Some((idx, joined));
                }
            }
        }
    }
    None
}

fn apply_breakpoints_and_start(
    sess: &mut ManagedDebugSession,
    script: &Path,
    breakpoints: &[BreakpointSpec],
    stop_on_entry: bool,
) -> Result<()> {
    if !breakpoints.is_empty() {
        let mut by_file: HashMap<PathBuf, Vec<BreakpointSpec>> = HashMap::new();
        for bp in breakpoints {
            let target = if bp.file.trim().is_empty() {
                script.to_path_buf()
            } else {
                PathBuf::from(&bp.file)
            };
            by_file.entry(target).or_default().push(bp.clone());
        }
        for (file, specs) in by_file {
            sess.set_breakpoints(&file, &specs)?;
        }
    }
    sess.configuration_done()?;
    // Wait briefly only if stop_on_entry or breakpoints are active; never hang for 10s on free-running apps!
    let wait_ms = if stop_on_entry || !breakpoints.is_empty() {
        600
    } else {
        80
    };
    let _ = sess.wait_until_stopped_timeout(Duration::from_millis(wait_ms));
    sess.refresh_state();
    Ok(())
}

fn spawn_monitored_process(
    target_path: &Path,
    config: &DebugLaunchConfig,
    working_dir: Option<&Path>,
    target_kind: DebugTargetKind,
    via_interpreter: Option<&Path>,
) -> Result<SessionBackend> {
    let mut cmd = match via_interpreter {
        Some(interp) => {
            let mut c = if config.use_external_console {
                console_command(interp)
            } else {
                pyhornet_core::hidden_command(interp)
            };
            c.arg("-u").arg(target_path);
            c
        }
        None => {
            if config.use_external_console {
                console_command(target_path)
            } else {
                pyhornet_core::hidden_command(target_path)
            }
        }
    };

    cmd.args(&config.args);
    if let Some(cwd) = working_dir {
        cmd.current_dir(cwd);
    }
    cmd.env("PYHORNET_DEBUGGABLE", "1");
    for (k, v) in &config.env_vars {
        cmd.env(k, v);
    }

    if config.use_external_console {
        cmd.stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    }

    let mut child = cmd.spawn().map_err(|e| {
        PyHornetError::Debugger(format!(
            "failed to launch '{}': {e}",
            target_path.display()
        ))
    })?;
    let pid = child.id();

    let output = Arc::new(Mutex::new(OutputRing::default()));
    let exceptions = Arc::new(Mutex::new(Vec::new()));

    push_output_line(
        &output,
        "debug",
        format!(
            "Launched {} (PID {pid}, mode=Launch & Monitor{}, args={:?})",
            target_path.display(),
            if config.use_external_console {
                ", external console"
            } else {
                ""
            },
            config.args
        ),
    );

    if config.use_external_console {
        push_output_line(
            &output,
            "debug",
            "Output is directed to the separate console window. Uncheck 'Run app in separate console window' to stream stdout/stderr here.".to_string(),
        );
    } else {
        if let Some(stdout) = child.stdout.take() {
            spawn_line_reader(stdout, "stdout", output.clone(), exceptions.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_line_reader(stderr, "stderr", output.clone(), exceptions.clone());
        }
    }

    let info = DebugSessionInfo {
        session_id: uuid::Uuid::new_v4().to_string(),
        target_path: target_path.to_string_lossy().into_owned(),
        target_kind,
        script_path: if via_interpreter.is_some() {
            target_path.to_string_lossy().into_owned()
        } else {
            String::new()
        },
        interpreter_path: via_interpreter
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| target_path.to_string_lossy().into_owned()),
        pid: Some(pid),
        dap_port: 0,
        adapter_backend: "pyhornet-launch-monitor".to_string(),
        mode: DebugMode::LaunchMonitor,
        instrumentation: config.instrumentation,
        launch_args: config.args.clone(),
        working_dir: working_dir.map(|d| d.to_string_lossy().into_owned()),
        authorization: DebugAuthorizationStatus::Debuggable,
        capabilities: DebugCapabilities::packaged_launch(),
        status: DebugSessionStatus::Running,
        stop_reason: None,
        active_thread_id: None,
        exit_code: None,
        attached: false,
        started_at: Utc::now().to_rfc3339(),
        last_exception: None,
    };

    Ok(SessionBackend::MonitoredProcess {
        info,
        child,
        output,
        exceptions,
    })
}
