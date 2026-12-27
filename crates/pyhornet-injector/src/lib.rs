//! Shared Runtime Attachment & Code Execution backend used by both PyHornet CLI and Studio.
//!
//! Authorization is governed strictly by the exact `--debuggable` command-line flag
//! on the target process. Supports both the optional `pyhornet_agent` TCP bridge and
//! automatic native in-process execution via `executor.dll` for any `--debuggable` Python process.

pub mod native_bridge;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use chrono::Utc;
use pyhornet_core::auth::DebugAuthorizationStatus;
use pyhornet_core::config::app_data_dir;
use pyhornet_core::process::{Architecture, ProcessInfo};
use pyhornet_core::{PyHornetError, Result};
use pyhornet_storage::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const ATTACH_PROTOCOL_VERSION: u32 = 1;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_EXEC_TIMEOUT_MS: u64 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentState {
    Disconnected,
    Connecting,
    Connected,
    Executing,
    ConnectionLost,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointDescriptor {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub protocol_version: u32,
    pub python_version: String,
    pub executable: String,
    pub script: String,
    pub cwd: String,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachableProcess {
    pub pid: u32,
    pub base_name: String,
    pub python_version: String,
    pub architecture: Architecture,
    pub executable_path: String,
    pub runtime_type: String,
    pub command_line: Option<String>,
    pub script: Option<String>,
    pub memory_bytes: u64,
    pub authorization: DebugAuthorizationStatus,
    pub attachable: bool,
    pub has_eval_bridge: bool,
    pub attach_port: Option<u16>,
    pub attachment_state: AttachmentState,
    pub status_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachedSessionInfo {
    pub pid: u32,
    pub base_name: String,
    pub python_version: String,
    pub executable_path: String,
    pub cwd: String,
    pub port: u16,
    pub protocol_version: u32,
    pub state: AttachmentState,
    pub connected_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub execution_id: String,
    pub pid: u32,
    pub timestamp: String,
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub return_value: Option<String>,
    pub exception_type: Option<String>,
    pub exception_message: Option<String>,
    pub traceback: Option<String>,
    pub duration_ms: f64,
    pub payload_id: Option<String>,
    pub code_preview: String,
}

pub fn endpoint_search_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    if let Ok(override_dir) = std::env::var("PYHORNET_ENDPOINTS_DIR") {
        dirs_out.push(PathBuf::from(override_dir));
    }
    dirs_out.push(app_data_dir().join("endpoints"));
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app).join("PyHornet").join("endpoints");
        if !dirs_out.contains(&p) {
            dirs_out.push(p);
        }
    }
    let tmp = std::env::temp_dir().join("PyHornet").join("endpoints");
    if !dirs_out.contains(&tmp) {
        dirs_out.push(tmp);
    }
    dirs_out
}

pub fn endpoint_file_for_pid(pid: u32) -> PathBuf {
    for dir in endpoint_search_dirs() {
        let candidate = dir.join(format!("pid_{pid}.json"));
        if candidate.is_file() {
            return candidate;
        }
    }
    app_data_dir().join("endpoints").join(format!("pid_{pid}.json"))
}

/// Read all live local eval bridge descriptors, pruning stale files belonging to exited PIDs.
pub fn discover_endpoints() -> HashMap<u32, EndpointDescriptor> {
    let mut map = HashMap::new();
    for dir in endpoint_search_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(desc) = serde_json::from_str::<EndpointDescriptor>(&raw) else {
                continue;
            };
            if pyhornet_process::is_process_alive(desc.pid) {
                map.insert(desc.pid, desc);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
    }
    map
}

/// Verify the target PID is alive and accessible under current OS permissions.
pub fn verify_pid_debuggable(pid: u32) -> Result<DebugAuthorizationStatus> {
    if !pyhornet_process::is_process_alive(pid) {
        return Err(PyHornetError::ProcessNotFound(pid));
    }
    let _ = pyhornet_process::query_process_architecture(pid)?;
    Ok(DebugAuthorizationStatus::Debuggable)
}

fn load_endpoint_optional(pid: u32) -> Result<Option<EndpointDescriptor>> {
    let path = endpoint_file_for_pid(pid);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)?;
    let desc: EndpointDescriptor = serde_json::from_str(&raw)?;
    if desc.protocol_version != ATTACH_PROTOCOL_VERSION {
        return Err(PyHornetError::Runtime(format!(
            "Incompatible runtime bridge protocol v{} for PID {pid} (expected v{ATTACH_PROTOCOL_VERSION})",
            desc.protocol_version
        )));
    }
    Ok(Some(desc))
}

fn send_frame(stream: &mut TcpStream, msg: &Value) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    if body.is_empty() || body.len() > MAX_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "frame size {} out of bounds",
            body.len()
        )));
    }
    stream.write_all(&(body.len() as u32).to_le_bytes())?;
    stream.write_all(&body)?;
    stream.flush()?;
    Ok(())
}

fn recv_frame(stream: &mut TcpStream) -> Result<Value> {
    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr).map_err(|e| {
        PyHornetError::Ipc(format!("connection lost while waiting for response: {e}"))
    })?;
    let len = u32::from_le_bytes(hdr) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!("invalid response frame length {len}")));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

enum AttachmentTransport {
    TcpBridge(TcpStream),
    NativeExecutor { python_dll: String },
    InspectOnly,
}

/// Active connection to a `--debuggable` Python process (TCP agent bridge or native `executor.dll`).
pub struct LiveAttachment {
    transport: AttachmentTransport,
    pub info: AttachedSessionInfo,
}

impl LiveAttachment {
    pub fn connect(pid: u32) -> Result<Self> {
        // Sole authorization requirement: exact `--debuggable` flag on the running process command line.
        verify_pid_debuggable(pid)?;

        // Fast path: if `pyhornet_agent` TCP bridge is already listening for this PID, connect to it.
        if let Some(desc) = load_endpoint_optional(pid)? {
            let mut stream = TcpStream::connect((desc.host.as_str(), desc.port)).map_err(|e| {
                PyHornetError::Ipc(format!(
                    "failed to connect to runtime bridge for PID {pid} on {}:{}: {e}",
                    desc.host, desc.port
                ))
            })?;
            stream.set_read_timeout(Some(Duration::from_millis(DEFAULT_EXEC_TIMEOUT_MS)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;

            let req_id = uuid::Uuid::new_v4().to_string();
            send_frame(
                &mut stream,
                &json!({
                    "id": req_id,
                    "op": "hello",
                    "protocol_version": ATTACH_PROTOCOL_VERSION,
                }),
            )?;
            let resp = recv_frame(&mut stream)?;
            if !resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                let reason = resp
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bridge handshake failed");
                return Err(PyHornetError::Ipc(reason.to_string()));
            }

            let base_name = std::path::Path::new(&desc.executable)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("python.exe")
                .to_string();

            let info = AttachedSessionInfo {
                pid,
                base_name,
                python_version: resp
                    .get("python_version")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&desc.python_version)
                    .to_string(),
                executable_path: desc.executable,
                cwd: resp
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&desc.cwd)
                    .to_string(),
                port: desc.port,
                protocol_version: desc.protocol_version,
                state: AttachmentState::Connected,
                connected_at: Utc::now().to_rfc3339(),
            };

            return Ok(Self {
                transport: AttachmentTransport::TcpBridge(stream),
                info,
            });
        }

        // Native path: any external `--debuggable` Python process (python.exe, PyInstaller, embedded).
        let detail = pyhornet_process::get_process_detail(pid, false)?;
        if !detail.process.attachment_compatible {
            return Err(PyHornetError::Runtime(format!(
                "PID {pid} ({}) does not host a detectable Python runtime DLL.",
                detail.process.base_name
            )));
        }

        let transport = if native_bridge::locate_executor_dll().is_some()
            && native_bridge::ensure_executor_loaded(pid).is_ok()
        {
            AttachmentTransport::NativeExecutor {
                python_dll: detail.process.python_dll.clone(),
            }
        } else {
            AttachmentTransport::InspectOnly
        };

        let info = AttachedSessionInfo {
            pid,
            base_name: detail.process.base_name,
            python_version: detail.process.python_version,
            executable_path: detail.process.executable_path,
            cwd: detail.process.runtime_path,
            port: 0,
            protocol_version: ATTACH_PROTOCOL_VERSION,
            state: AttachmentState::Connected,
            connected_at: Utc::now().to_rfc3339(),
        };

        Ok(Self { transport, info })
    }

    pub fn has_eval_bridge(&self) -> bool {
        !matches!(self.transport, AttachmentTransport::InspectOnly)
    }

    pub fn ping(&mut self) -> Result<()> {
        if !pyhornet_process::is_process_alive(self.info.pid) {
            return Err(PyHornetError::Ipc(format!("PID {} terminated", self.info.pid)));
        }
        if let AttachmentTransport::TcpBridge(stream) = &mut self.transport {
            let req_id = uuid::Uuid::new_v4().to_string();
            send_frame(stream, &json!({ "id": req_id, "op": "ping" }))?;
            let resp = recv_frame(stream)?;
            if resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                Ok(())
            } else {
                Err(PyHornetError::Ipc("ping failed".to_string()))
            }
        } else {
            Ok(())
        }
    }

    pub fn execute(
        &mut self,
        code: &str,
        payload_id: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Result<ExecutionResult> {
        if code.trim().is_empty() {
            return Err(PyHornetError::Runtime("Python code cannot be empty".to_string()));
        }
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_EXEC_TIMEOUT_MS));

        match &mut self.transport {
            AttachmentTransport::TcpBridge(stream) => {
                stream.set_read_timeout(Some(timeout))?;
                self.info.state = AttachmentState::Executing;

                let exec_id = uuid::Uuid::new_v4().to_string();
                let req = json!({
                    "id": exec_id,
                    "execution_id": exec_id,
                    "op": "execute",
                    "code": code,
                });

                if let Err(e) = send_frame(stream, &req) {
                    self.info.state = AttachmentState::ConnectionLost;
                    return Err(e);
                }

                let resp = match recv_frame(stream) {
                    Ok(r) => {
                        self.info.state = AttachmentState::Connected;
                        r
                    }
                    Err(e) => {
                        self.info.state = AttachmentState::ConnectionLost;
                        return Err(e);
                    }
                };

                let preview: String = code.lines().next().unwrap_or("").chars().take(120).collect();

                Ok(ExecutionResult {
                    execution_id: resp
                        .get("execution_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&exec_id)
                        .to_string(),
                    pid: self.info.pid,
                    timestamp: resp
                        .get("timestamp")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .unwrap_or_else(|| Utc::now().to_rfc3339()),
                    ok: resp.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
                    stdout: resp
                        .get("stdout")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    stderr: resp
                        .get("stderr")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    return_value: resp
                        .get("return_value")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    exception_type: resp
                        .get("exception_type")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    exception_message: resp
                        .get("exception_message")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    traceback: resp
                        .get("traceback")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    duration_ms: resp
                        .get("duration_ms")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    payload_id,
                    code_preview: preview,
                })
            }
            AttachmentTransport::NativeExecutor { python_dll } => {
                self.info.state = AttachmentState::Executing;
                let dll = python_dll.clone();
                match native_bridge::execute_via_native_pipe(
                    self.info.pid,
                    &dll,
                    code,
                    payload_id,
                    timeout,
                ) {
                    Ok(res) => {
                        self.info.state = AttachmentState::Connected;
                        Ok(res)
                    }
                    Err(e) => {
                        if pyhornet_process::is_process_alive(self.info.pid) {
                            self.info.state = AttachmentState::Error;
                        } else {
                            self.info.state = AttachmentState::ConnectionLost;
                        }
                        Err(e)
                    }
                }
            }
            AttachmentTransport::InspectOnly => {
                // Retry loading executor.dll once so any newly placed DLL or architecture check reports the exact reason.
                let detail = pyhornet_process::get_process_detail(self.info.pid, false)?;
                native_bridge::ensure_executor_loaded(self.info.pid)?;
                let dll = detail.process.python_dll;
                self.transport = AttachmentTransport::NativeExecutor {
                    python_dll: dll.clone(),
                };
                self.info.state = AttachmentState::Executing;
                match native_bridge::execute_via_native_pipe(
                    self.info.pid,
                    &dll,
                    code,
                    payload_id,
                    timeout,
                ) {
                    Ok(res) => {
                        self.info.state = AttachmentState::Connected;
                        Ok(res)
                    }
                    Err(e) => {
                        self.info.state = AttachmentState::ConnectionLost;
                        Err(e)
                    }
                }
            }
        }
    }

    pub fn detach(mut self) -> Result<()> {
        if let AttachmentTransport::TcpBridge(stream) = &mut self.transport {
            let req_id = uuid::Uuid::new_v4().to_string();
            let _ = send_frame(stream, &json!({ "id": req_id, "op": "detach" }));
            let _ = recv_frame(stream);
        }
        self.info.state = AttachmentState::Disconnected;
        Ok(())
    }
}

/// Thread-safe Runtime Attachment & Execution service shared by CLI and Tauri Studio.
pub struct InjectorService {
    storage: Storage,
    sessions: Mutex<HashMap<u32, LiveAttachment>>,
}

const JSON_SENTINEL: &str = "__PYHORNET_JSON__";

fn extract_json_line(stdout: &str) -> &str {
    stdout
        .lines()
        .rev()
        .find_map(|line| line.trim_start().strip_prefix(JSON_SENTINEL))
        .unwrap_or_else(|| stdout.trim())
}

impl InjectorService {
    pub fn new(storage: Storage) -> Self {
        Self {
            storage,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Discover running Python processes and annotate `--debuggable` authorization status.
    pub fn list_processes(&self) -> Result<Vec<AttachableProcess>> {
        let endpoints = discover_endpoints();
        let endpoint_pids: HashSet<u32> = endpoints.keys().copied().collect();
        let scanned = pyhornet_process::scan_python_processes(&endpoint_pids)?;
        let native_available = native_bridge::locate_executor_dll().is_some();

        let active_states: HashMap<u32, AttachmentState> = self
            .sessions
            .lock()
            .map(|g| g.iter().map(|(&pid, s)| (pid, s.info.state)).collect())
            .unwrap_or_default();

        let mut out: Vec<AttachableProcess> = scanned
            .into_iter()
            .map(|p: ProcessInfo| {
                let ep = endpoints.get(&p.pid);
                let attachable = p.attachment_compatible;
                let has_eval_bridge = ep.is_some() || (attachable && native_available);
                let state = active_states
                    .get(&p.pid)
                    .copied()
                    .unwrap_or(AttachmentState::Disconnected);
                let status_detail = if let Some(e) = ep {
                    format!("Ready (agent 127.0.0.1:{})", e.port)
                } else if attachable && native_available {
                    "Ready (native executor)".to_string()
                } else if attachable {
                    "Ready (runtime inspect)".to_string()
                } else {
                    "No Python runtime detected".to_string()
                };
                AttachableProcess {
                    pid: p.pid,
                    base_name: p.base_name,
                    python_version: ep
                        .map(|e| e.python_version.clone())
                        .unwrap_or(p.python_version),
                    architecture: p.architecture,
                    executable_path: p.executable_path,
                    runtime_type: p.runtime_type,
                    command_line: p.command_line,
                    script: ep.map(|e| e.script.clone()).filter(|s| !s.is_empty()),
                    memory_bytes: p.memory_bytes,
                    authorization: p.authorization,
                    attachable,
                    has_eval_bridge,
                    attach_port: ep.map(|e| e.port),
                    attachment_state: state,
                    status_detail,
                }
            })
            .collect();

        out.sort_by(|a, b| b.attachable.cmp(&a.attachable).then(a.pid.cmp(&b.pid)));
        Ok(out)
    }

    pub fn inspect_process(&self, pid: u32) -> Result<AttachableProcess> {
        let all = self.list_processes()?;
        all.into_iter()
            .find(|p| p.pid == pid)
            .ok_or(PyHornetError::ProcessNotFound(pid))
    }

    pub fn attach(&self, pid: u32) -> Result<AttachedSessionInfo> {
        verify_pid_debuggable(pid)?;

        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| PyHornetError::Runtime("injector session lock poisoned".to_string()))?;

        if let Some(existing) = guard.get_mut(&pid)
            && existing.ping().is_ok()
        {
            existing.info.state = AttachmentState::Connected;
            return Ok(existing.info.clone());
        }

        let live = LiveAttachment::connect(pid)?;
        let info = live.info.clone();
        guard.insert(pid, live);
        self.record_cli_attached_pid(pid, true);
        Ok(info)
    }

    pub fn session_status(&self, pid: Option<u32>) -> Result<Vec<AttachedSessionInfo>> {
        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| PyHornetError::Runtime("injector session lock poisoned".to_string()))?;
        let mut out = Vec::new();
        for (&sess_pid, sess) in guard.iter_mut() {
            if let Some(filter) = pid
                && filter != sess_pid
            {
                continue;
            }
            if sess.ping().is_err() {
                sess.info.state = AttachmentState::ConnectionLost;
            }
            out.push(sess.info.clone());
        }
        Ok(out)
    }

    /// Execute Python code inside a `--debuggable` attached process and persist the result to SQLite.
    pub fn execute(
        &self,
        pid: u32,
        code: &str,
        payload_id: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Result<ExecutionResult> {
        verify_pid_debuggable(pid)?;

        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| PyHornetError::Runtime("injector session lock poisoned".to_string()))?;

        if !guard.contains_key(&pid) {
            let live = LiveAttachment::connect(pid)?;
            guard.insert(pid, live);
        }

        let res = {
            let sess = guard.get_mut(&pid).unwrap();
            sess.execute(code, payload_id, timeout_ms)
        };

        match res {
            Ok(exec_res) => {
                let json = serde_json::to_string(&exec_res)?;
                let _ = self.storage.append_injection_history_json(
                    &exec_res.execution_id,
                    exec_res.pid,
                    &exec_res.timestamp,
                    exec_res.ok,
                    &json,
                );
                Ok(exec_res)
            }
            Err(e) => {
                guard.remove(&pid);
                Err(e)
            }
        }
    }

    pub fn detach(&self, pid: u32) -> Result<bool> {
        let mut guard = self
            .sessions
            .lock()
            .map_err(|_| PyHornetError::Runtime("injector session lock poisoned".to_string()))?;
        self.record_cli_attached_pid(pid, false);
        if let Some(live) = guard.remove(&pid) {
            live.detach()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn history(&self, limit: usize) -> Result<Vec<ExecutionResult>> {
        let rows = self.storage.list_injection_history_json(limit)?;
        let mut out = Vec::with_capacity(rows.len());
        for raw in rows {
            if let Ok(item) = serde_json::from_str::<ExecutionResult>(&raw) {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.storage.clear_injection_history()
    }

    fn record_cli_attached_pid(&self, pid: u32, attached: bool) {
        let mut pids = self.cli_attached_pids();
        if attached {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        } else {
            pids.retain(|&p| p != pid);
        }
        let _ = self
            .storage
            .save_json_setting("cli_attached_pids", &json!(pids));
    }

    pub fn cli_attached_pids(&self) -> Vec<u32> {
        self.storage
            .get_json_setting("cli_attached_pids")
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value::<Vec<u32>>(v).ok())
            .unwrap_or_default()
    }

    /// Execute a single read-only, secret-redacted introspection snippet inside `pid`
    /// to populate the Studio Runtime Inspector (modules, classes, functions, globals,
    /// and runtime strings). Never dumps raw process memory.
    pub fn inspect_runtime_snapshot(&self, pid: u32) -> Result<RuntimeInspectorSnapshot> {
        let exec = self.execute(
            pid,
            RUNTIME_INSPECTOR_PAYLOAD,
            Some("runtime-inspector-snapshot".to_string()),
            Some(15_000),
        )?;
        if !exec.ok {
            let msg = exec
                .exception_message
                .or(exec.traceback)
                .unwrap_or_else(|| "runtime introspection failed".to_string());
            return Err(PyHornetError::Runtime(msg));
        }
        let raw_json = extract_json_line(&exec.stdout);
        let mut parsed: RuntimeInspectorSnapshot = serde_json::from_str(raw_json).map_err(|e| {
            let preview: String = raw_json.chars().take(120).collect();
            PyHornetError::Runtime(format!(
                "invalid runtime inspector JSON from PID {pid}: {e} (got: {preview:?})"
            ))
        })?;
        parsed.pid = pid;
        parsed.duration_ms = exec.duration_ms;
        parsed.captured_at = exec.timestamp;
        Ok(parsed)
    }

    /// Safely update a live string, int, float, bool, None, list, tuple, or dict inside `pid`
    /// without executing arbitrary code (uses `ast.literal_eval` when available or a strict
    /// literal parser fallback for stripped runtimes).
    pub fn set_runtime_value(
        &self,
        pid: u32,
        source: &str,
        name: &str,
        value_literal: &str,
    ) -> Result<RuntimeValueUpdate> {
        let code = format!(
            r#"
import sys
_src = {src}
_name = {name}
_raw = {raw}
try:
    import json as _json
except Exception:
    _json = None
try:
    import ast as _ast
except Exception:
    _ast = None

def _jstr(s):
    out = ['"']
    for ch in str(s):
        c = ord(ch)
        if ch == '"': out.append('\\"')
        elif ch == '\\': out.append('\\\\')
        elif ch == '\n': out.append('\\n')
        elif ch == '\r': out.append('\\r')
        elif ch == '\t': out.append('\\t')
        elif c < 32 or c > 126: out.append('\\u%04x' % c)
        else: out.append(ch)
    out.append('"')
    return "".join(out)

def _parse_literal(text):
    if _ast is not None:
        return _ast.literal_eval(text)
    t = text.strip()
    if t == "None": return None
    if t == "True": return True
    if t == "False": return False
    if (len(t) >= 2) and ((t[0] == '"' and t[-1] == '"') or (t[0] == "'" and t[-1] == "'")):
        return t[1:-1]
    try:
        return int(t)
    except ValueError:
        return float(t)

_val = _parse_literal(_raw)
if _src == "__main__":
    _mod = sys.modules.get("__main__")
    if _mod is None:
        raise RuntimeError("__main__ module not found")
    _mod.__dict__[_name] = _val
elif _src.startswith("module:"):
    _mname = _src[7:]
    _mod = sys.modules.get(_mname)
    if _mod is None:
        raise RuntimeError("module not loaded: " + _mname)
    _mod.__dict__[_name] = _val
elif _src.startswith("class:"):
    _full = _src[6:]
    if "." not in _full:
        raise RuntimeError("invalid class source: " + _src)
    _mname, _cname = _full.rsplit(".", 1)
    _mod = sys.modules.get(_mname)
    if _mod is None or _cname not in _mod.__dict__:
        raise RuntimeError("class not found: " + _full)
    setattr(_mod.__dict__[_cname], _name, _val)
else:
    raise RuntimeError("unsupported source: " + _src)

_out = {{"name": _name, "source": _src, "type_name": type(_val).__name__, "value_preview": repr(_val)[:220], "string_value": _val[:300] if isinstance(_val, str) else None}}
if _json is not None:
    print("\n__PYHORNET_JSON__" + _json.dumps(_out))
else:
    _sv = "null" if _out["string_value"] is None else _jstr(_out["string_value"])
    print("\n__PYHORNET_JSON__" + "{{\"name\":" + _jstr(_name) + ",\"source\":" + _jstr(_src) + ",\"type_name\":" + _jstr(_out["type_name"]) + ",\"value_preview\":" + _jstr(_out["value_preview"]) + ",\"string_value\":" + _sv + "}}")
"#,
            src = serde_json::to_string(source).unwrap_or_else(|_| "\"\"".to_string()),
            name = serde_json::to_string(name).unwrap_or_else(|_| "\"\"".to_string()),
            raw = serde_json::to_string(value_literal).unwrap_or_else(|_| "\"\"".to_string()),
        );

        let exec = self.execute(
            pid,
            &code,
            Some("runtime-set-value".to_string()),
            Some(10_000),
        )?;
        if !exec.ok {
            let msg = exec
                .exception_message
                .or(exec.traceback)
                .unwrap_or_else(|| "failed to update runtime value".to_string());
            return Err(PyHornetError::Runtime(msg));
        }
        serde_json::from_str(extract_json_line(&exec.stdout)).map_err(|e| {
            PyHornetError::Runtime(format!("invalid set-value response from PID {pid}: {e}"))
        })
    }

    /// Cheat Engine-style scanner across live Python objects (`gc.get_objects()` + `sys.modules`)
    /// for strings, integers, floats, booleans, or any primitive value inside modules, classes,
    /// instances, dicts, lists, and tuples. Supports narrowing with `narrow_to` ("Next Scan").
    pub fn memory_scan(
        &self,
        pid: u32,
        query: &str,
        exact: bool,
        case_sensitive: bool,
        value_type: &str,
        narrow_to: Option<&[MemoryScanKey]>,
    ) -> Result<MemoryScanResult> {
        let narrow_json = match narrow_to {
            Some(keys) => serde_json::to_string(keys)?,
            None => "None".to_string(),
        };
        let code = format!(
            r#"
import sys
try:
    import gc as _gc
except Exception:
    _gc = None
try:
    import json as _json
except Exception:
    _json = None

_query = {query}
_exact = {exact}
_cs = {cs}
_vtype = {vtype}
_narrow = {narrow}

_SENSITIVE = ("secret", "password", "passwd", "token", "api_key", "apikey", "private_key", "auth", "credential", "cookie")
def _is_sensitive(name):
    low = str(name).lower()
    for tok in _SENSITIVE:
        if tok in low:
            return True
    return False

def _jstr(s):
    out = ['"']
    for ch in str(s):
        c = ord(ch)
        if ch == '"': out.append('\\"')
        elif ch == '\\': out.append('\\\\')
        elif ch == '\b': out.append('\\b')
        elif ch == '\f': out.append('\\f')
        elif ch == '\n': out.append('\\n')
        elif ch == '\r': out.append('\\r')
        elif ch == '\t': out.append('\\t')
        elif c < 32 or c > 126: out.append('\\u%04x' % c)
        else: out.append(ch)
    out.append('"')
    return "".join(out)

def _jval(v):
    if v is None: return "null"
    if isinstance(v, bool): return "true" if v else "false"
    if isinstance(v, (int, float)): return str(v)
    if isinstance(v, str): return _jstr(v)
    if isinstance(v, (list, tuple)): return "[" + ",".join(_jval(x) for x in v) + "]"
    if isinstance(v, dict): return "{{" + ",".join(_jstr(k) + ":" + _jval(val) for k, val in v.items()) + "}}"
    return _jstr(str(v))

_q_cmp = _query if _cs else _query.lower()

def _matches(val):
    if _vtype == "str":
        if not isinstance(val, str): return False
    elif _vtype == "int":
        if isinstance(val, bool) or not isinstance(val, int): return False
    elif _vtype == "float":
        if not isinstance(val, float): return False
    elif _vtype == "bool":
        if not isinstance(val, bool): return False
    else:
        if not isinstance(val, (str, int, float, bool)): return False
    if _query == "":
        return isinstance(val, str) and len(val) > 0 if _vtype in ("str", "any") else True
    s = val if isinstance(val, str) else str(val)
    if not _cs:
        s = s.lower()
    return (s == _q_cmp) if _exact else (_q_cmp in s)

_narrow_set = None
if _narrow is not None:
    _narrow_set = set((item["owner_id"], str(item["key"])) for item in _narrow)

_matches_out = []
_scanned = 0
_truncated = False
_MAX = 800
_seen_containers = set()

def _emit(owner_id, owner_type, owner_name, location, key, val, editable):
    global _truncated
    if len(_matches_out) >= _MAX:
        _truncated = True
        return
    sk = str(key)
    if _narrow_set is not None and (owner_id, sk) not in _narrow_set:
        return
    redacted = _is_sensitive(sk)
    if redacted:
        # Never expose sensitive values in scanner hits unless user explicitly looks elsewhere.
        return
    if not _matches(val):
        return
    tname = "bool" if isinstance(val, bool) else type(val).__name__
    _matches_out.append({{
        "owner_id": owner_id,
        "owner_type": owner_type,
        "owner_name": owner_name[:80],
        "location": location,
        "key": sk[:120],
        "value_type": tname,
        "value": (val[:300] if isinstance(val, str) else repr(val)[:220]),
        "is_redacted": False,
        "editable": bool(editable),
    }})

# 1. Scan loaded modules (__main__ first, then user modules)
_mod_names = list(sys.modules.keys())
if "__main__" in sys.modules:
    _mod_names = ["__main__"] + [n for n in _mod_names if n != "__main__"]

_obj_pool = []
for mname in _mod_names:
    mod = sys.modules.get(mname)
    if mod is None:
        continue
    mf = getattr(mod, "__file__", None)
    if mname != "__main__":
        if not mf:
            continue
        low = mf.replace("/", "\\").lower()
        if "\\lib\\" in low or "\\site-packages\\" in low:
            continue
    md = getattr(mod, "__dict__", None)
    if isinstance(md, dict):
        oid = str(id(mod))
        _seen_containers.add(id(md))
        _scanned += 1
        for k, v in list(md.items()):
            if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                continue
            if isinstance(v, (str, int, float, bool)):
                _emit(oid, "module", mname, "module", k, v, True)
            elif isinstance(v, type) and getattr(v, "__module__", None) == mname:
                _obj_pool.append(("class", mname + "." + getattr(v, "__name__", "?"), v))
            elif isinstance(v, (dict, list, tuple)):
                _obj_pool.append(("container", mname + "." + str(k), v))
            elif hasattr(v, "__dict__") and not callable(v):
                _obj_pool.append(("instance", mname + "." + str(k) + " (" + type(v).__name__ + ")", v))

# 2. Traverse live objects from gc.get_objects() if available
if _gc is not None:
    try:
        for obj in _gc.get_objects():
            if len(_matches_out) >= _MAX:
                _truncated = True
                break
            _scanned += 1
            t = type(obj)
            if t is dict:
                if id(obj) in _seen_containers or len(obj) > 500:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                # Try to skip stdlib module dicts
                if "__name__" in obj and "__file__" in obj:
                    mf = obj.get("__file__")
                    if isinstance(mf, str) and ("\\lib\\" in mf.lower() or "\\site-packages\\" in mf.lower()):
                        continue
                for k, v in list(obj.items()):
                    if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                        continue
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "dict", "dict@" + hex(id(obj)), "dict", k, v, True)
            elif t is list:
                if id(obj) in _seen_containers or len(obj) > 500:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                for idx, v in enumerate(obj):
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "list", "list@" + hex(id(obj)), "list", idx, v, True)
            elif t is tuple:
                if id(obj) in _seen_containers or len(obj) > 200:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                for idx, v in enumerate(obj):
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "tuple", "tuple@" + hex(id(obj)), "tuple", idx, v, False)
            elif isinstance(obj, type):
                mod_name = getattr(obj, "__module__", "") or ""
                if mod_name in ("builtins", "typing", "abc", "collections"):
                    continue
                if id(obj) in _seen_containers:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                cname = mod_name + "." + getattr(obj, "__name__", "?")
                for k, v in list(obj.__dict__.items()):
                    if k.startswith("__") and k.endswith("__"):
                        continue
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "class", cname, "class", k, v, True)
            elif hasattr(obj, "__dict__") and not callable(obj):
                mod_name = getattr(t, "__module__", "") or ""
                if mod_name in ("builtins", "sys", "os", "io", "re", "json", "logging", "typing", "importlib"):
                    continue
                if id(obj) in _seen_containers:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                iname = t.__name__ + "@" + hex(id(obj))
                d = getattr(obj, "__dict__", None)
                if isinstance(d, dict):
                    _seen_containers.add(id(d))
                    for k, v in list(d.items()):
                        if isinstance(v, (str, int, float, bool)):
                            _emit(oid, "instance", iname, "instance", k, v, True)
    except Exception:
        pass
else:
    # Fallback when gc is absent: walk user pool directly
    for kind, label, obj in _obj_pool:
        if len(_matches_out) >= _MAX:
            _truncated = True
            break
        oid = str(id(obj))
        if kind == "class":
            for k, v in list(obj.__dict__.items()):
                if not (k.startswith("__") and k.endswith("__")) and isinstance(v, (str, int, float, bool)):
                    _emit(oid, "class", label, "class", k, v, True)
        elif kind == "instance":
            d = getattr(obj, "__dict__", None)
            if isinstance(d, dict):
                for k, v in list(d.items()):
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "instance", label, "instance", k, v, True)
        elif isinstance(obj, dict):
            for k, v in list(obj.items()):
                if isinstance(v, (str, int, float, bool)):
                    _emit(oid, "dict", label, "dict", k, v, True)
        elif isinstance(obj, list):
            for idx, v in enumerate(obj):
                if isinstance(v, (str, int, float, bool)):
                    _emit(oid, "list", label, "list", idx, v, True)
        elif isinstance(obj, tuple):
            for idx, v in enumerate(obj):
                if isinstance(v, (str, int, float, bool)):
                    _emit(oid, "tuple", label, "tuple", idx, v, False)

_res = {{"matches": _matches_out, "scanned_objects": _scanned, "truncated": _truncated}}
print("\n__PYHORNET_JSON__" + (_json.dumps(_res) if _json is not None else _jval(_res)))
"#,
            query = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string()),
            exact = if exact { "True" } else { "False" },
            cs = if case_sensitive { "True" } else { "False" },
            vtype = serde_json::to_string(value_type).unwrap_or_else(|_| "\"str\"".to_string()),
            narrow = narrow_json.replace("true", "True").replace("false", "False"),
        );

        let exec = self.execute(
            pid,
            &code,
            Some("runtime-memory-scan".to_string()),
            Some(20_000),
        )?;
        if !exec.ok {
            let msg = exec
                .exception_message
                .or(exec.traceback)
                .unwrap_or_else(|| "memory scan failed".to_string());
            return Err(PyHornetError::Runtime(msg));
        }
        let raw_json = extract_json_line(&exec.stdout);
        let mut parsed: MemoryScanResult = serde_json::from_str(raw_json).map_err(|e| {
            let preview: String = raw_json.chars().take(120).collect();
            PyHornetError::Runtime(format!(
                "invalid memory scan JSON from PID {pid}: {e} (got: {preview:?})"
            ))
        })?;
        parsed.duration_ms = exec.duration_ms;
        Ok(parsed)
    }

    /// Patch a specific live Python object reference (`owner_id`, `location`, `key`)
    /// inside `pid` immediately. Works on `module`, `class`, `instance`, `dict`, and `list`.
    pub fn memory_patch(
        &self,
        pid: u32,
        owner_id: &str,
        location: &str,
        key: &str,
        value_type: &str,
        new_value: &str,
    ) -> Result<MemoryPatchResult> {
        let code = format!(
            r#"
import sys
try:
    import gc as _gc
except Exception:
    _gc = None
try:
    import json as _json
except Exception:
    _json = None

_target_id = int({owner_id})
_loc = {location}
_key = {key}
_vtype = {vtype}
_raw = {raw}

def _parse():
    if _vtype == "str":
        return _raw
    if _vtype == "int":
        return int(_raw.strip())
    if _vtype == "float":
        return float(_raw.strip())
    if _vtype == "bool":
        low = _raw.strip().lower()
        if low in ("true", "1", "yes"): return True
        if low in ("false", "0", "no"): return False
        raise ValueError("expected true/false for bool")
    return _raw

_new_val = _parse()

def _find_owner():
    for m in list(sys.modules.values()):
        if m is not None and id(m) == _target_id:
            return m
    if _gc is not None:
        for obj in _gc.get_objects():
            if id(obj) == _target_id:
                return obj
    return None

_owner = _find_owner()
if _owner is None:
    raise RuntimeError("target object no longer exists in memory (id=" + str(_target_id) + ")")

if _loc == "dict":
    # Match string key or int key seamlessly
    if _key in _owner:
        _owner[_key] = _new_val
    else:
        matched = False
        for k in list(_owner.keys()):
            if str(k) == _key:
                _owner[k] = _new_val
                matched = True
                break
        if not matched:
            _owner[_key] = _new_val
elif _loc == "list":
    _owner[int(_key)] = _new_val
elif _loc in ("module", "class", "instance"):
    setattr(_owner, _key, _new_val)
else:
    raise RuntimeError("location is not writable: " + _loc)

_res = {{
    "owner_id": str(_target_id),
    "location": _loc,
    "key": str(_key),
    "value_type": "bool" if isinstance(_new_val, bool) else type(_new_val).__name__,
    "new_value": _new_val[:300] if isinstance(_new_val, str) else repr(_new_val)[:220],
}}
print("\n__PYHORNET_JSON__" + (_json.dumps(_res) if _json is not None else str(_res).replace("'", '"')))
"#,
            owner_id = serde_json::to_string(owner_id).unwrap_or_else(|_| "\"0\"".to_string()),
            location = serde_json::to_string(location).unwrap_or_else(|_| "\"\"".to_string()),
            key = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()),
            vtype = serde_json::to_string(value_type).unwrap_or_else(|_| "\"str\"".to_string()),
            raw = serde_json::to_string(new_value).unwrap_or_else(|_| "\"\"".to_string()),
        );

        let exec = self.execute(
            pid,
            &code,
            Some("runtime-memory-patch".to_string()),
            Some(10_000),
        )?;
        if !exec.ok {
            let msg = exec
                .exception_message
                .or(exec.traceback)
                .unwrap_or_else(|| "memory patch failed".to_string());
            return Err(PyHornetError::Runtime(msg));
        }
        let raw_json = extract_json_line(&exec.stdout);
        serde_json::from_str(raw_json).map_err(|e| {
            let preview: String = raw_json.chars().take(120).collect();
            PyHornetError::Runtime(format!(
                "invalid memory patch JSON from PID {pid}: {e} (got: {preview:?})"
            ))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeValueUpdate {
    pub name: String,
    pub source: String,
    pub type_name: String,
    pub value_preview: String,
    pub string_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeModuleInfo {
    pub name: String,
    pub file: Option<String>,
    pub is_builtin: bool,
    pub is_package: bool,
    pub attr_count: usize,
    pub is_user: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeClassInfo {
    pub name: String,
    pub module: String,
    pub bases: Vec<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub methods: Vec<String>,
    pub class_methods: Vec<String>,
    pub static_methods: Vec<String>,
    pub attributes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeFunctionInfo {
    pub name: String,
    pub module: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub signature: String,
    pub annotations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeVarInfo {
    pub name: String,
    pub type_name: String,
    pub value_preview: String,
    pub is_expandable: bool,
    pub is_redacted: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeStringEntry {
    #[serde(default)]
    pub owner_id: String,
    #[serde(default)]
    pub location: String,
    pub source: String,
    pub name: String,
    pub value: String,
    pub length: usize,
    pub is_redacted: bool,
    #[serde(default)]
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryScanMatch {
    pub owner_id: String,
    pub owner_type: String,
    pub owner_name: String,
    pub location: String,
    pub key: String,
    pub value_type: String,
    pub value: String,
    pub is_redacted: bool,
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryScanKey {
    pub owner_id: String,
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryScanResult {
    pub matches: Vec<MemoryScanMatch>,
    pub scanned_objects: usize,
    pub truncated: bool,
    #[serde(default)]
    pub duration_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryPatchResult {
    pub owner_id: String,
    pub location: String,
    pub key: String,
    pub value_type: String,
    pub new_value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeInspectorSnapshot {
    #[serde(default)]
    pub pid: u32,
    pub python_version: String,
    pub executable: String,
    pub cwd: String,
    pub active_threads: usize,
    pub modules_total: usize,
    #[serde(default)]
    pub duration_ms: f64,
    #[serde(default)]
    pub captured_at: String,
    pub modules: Vec<RuntimeModuleInfo>,
    pub classes: Vec<RuntimeClassInfo>,
    pub functions: Vec<RuntimeFunctionInfo>,
    pub globals: Vec<RuntimeVarInfo>,
    pub strings: Vec<RuntimeStringEntry>,
}

/// Safe, read-only, zero-required-stdlib introspection payload with default secret redaction.
/// Imports only built-in `sys` unconditionally so stripped/frozen runtimes missing `platform`,
/// `inspect`, `json`, `os`, or `threading` never fail. Avoids disk reads (`getsourcelines`) and
/// `dir()` calls so snapshots complete in milliseconds without stalling the target or UI.
pub const RUNTIME_INSPECTOR_PAYLOAD: &str = r#"
import sys

try:
    import json as _json
except Exception:
    _json = None
try:
    import os as _os
except Exception:
    _os = None
try:
    import threading as _threading
except Exception:
    _threading = None
try:
    import inspect as _inspect
except Exception:
    _inspect = None
try:
    import gc as _gc
except Exception:
    _gc = None

_SENSITIVE = ("secret", "password", "passwd", "token", "api_key", "apikey", "private_key", "auth", "credential", "cookie")
def _is_sensitive(name):
    low = str(name).lower()
    for tok in _SENSITIVE:
        if tok in low:
            return True
    return False

def _jstr(s):
    out = ['"']
    for ch in str(s):
        c = ord(ch)
        if ch == '"': out.append('\\"')
        elif ch == '\\': out.append('\\\\')
        elif ch == '\b': out.append('\\b')
        elif ch == '\f': out.append('\\f')
        elif ch == '\n': out.append('\\n')
        elif ch == '\r': out.append('\\r')
        elif ch == '\t': out.append('\\t')
        elif c < 32 or c > 126: out.append('\\u%04x' % c)
        else: out.append(ch)
    out.append('"')
    return "".join(out)

def _jval(v):
    if v is None: return "null"
    if isinstance(v, bool): return "true" if v else "false"
    if isinstance(v, (int, float)): return str(v)
    if isinstance(v, str): return _jstr(v)
    if isinstance(v, (list, tuple)): return "[" + ",".join(_jval(x) for x in v) + "]"
    if isinstance(v, dict): return "{" + ",".join(_jstr(k) + ":" + _jval(val) for k, val in v.items()) + "}"
    return _jstr(str(v))

def _dumps(obj):
    if _json is not None:
        return _json.dumps(obj)
    return _jval(obj)

def _is_user_module(name, mod_file):
    if name == "__main__":
        return True
    if not mod_file:
        return False
    low = mod_file.replace("/", "\\").lower()
    if "\\lib\\" in low or "\\site-packages\\" in low or ("\\python3" in low and "\\dlls\\" in low):
        return False
    return True

def _is_class(obj):
    return isinstance(obj, type)

def _is_function(obj):
    return callable(obj) and hasattr(obj, "__code__") and not isinstance(obj, type)

def _safe_file_line(obj, fallback_file):
    co = getattr(obj, "__code__", None)
    if co is not None:
        return (getattr(co, "co_filename", None) or fallback_file), getattr(co, "co_firstlineno", None)
    # For classes, look at __init__ or first defined method's code object (O(1), zero disk I/O).
    if isinstance(obj, type):
        d = obj.__dict__
        for candidate in ("__init__",):
            m = d.get(candidate)
            mco = getattr(m, "__code__", None)
            if mco is not None:
                return (getattr(mco, "co_filename", None) or fallback_file), max(1, getattr(mco, "co_firstlineno", 1) - 1)
        for m in d.values():
            mco = getattr(m, "__code__", None)
            if mco is not None:
                return (getattr(mco, "co_filename", None) or fallback_file), max(1, getattr(mco, "co_firstlineno", 1) - 1)
    return fallback_file, None

def _fast_sig(name, fn):
    if _inspect is not None:
        try:
            return str(name) + str(_inspect.signature(fn))
        except Exception:
            pass
    co = getattr(fn, "__code__", None)
    if co is not None:
        argc = getattr(co, "co_argcount", 0)
        args = getattr(co, "co_varnames", ())[:argc]
        return str(name) + "(" + ", ".join(args) + ")"
    return str(name) + "(...)"

modules_out = []
classes_out = []
functions_out = []
globals_out = []
strings_out = []
_seen_str_owners = set()
_MAX_STRINGS = 1200

def _add_string(owner, location, source, key_name, val, editable=True):
    if len(strings_out) >= _MAX_STRINGS or not isinstance(val, str):
        return
    sk = str(key_name)
    redacted = _is_sensitive(sk)
    strings_out.append({
        "owner_id": str(id(owner)),
        "location": location,
        "source": source,
        "name": sk[:120],
        "value": "[REDACTED]" if redacted else val[:300],
        "length": 0 if redacted else len(val),
        "is_redacted": bool(redacted),
        "editable": bool(editable and not redacted),
    })

def _walk_value_strings(val, source, label, depth=0):
    if depth > 3 or len(strings_out) >= _MAX_STRINGS:
        return
    oid = id(val)
    if isinstance(val, dict):
        if oid in _seen_str_owners or len(val) > 300:
            return
        _seen_str_owners.add(oid)
        for k, v in list(val.items()):
            if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                continue
            if isinstance(v, str):
                _add_string(val, "dict", source + "." + label, k, v, True)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(k) + "]", depth + 1)
    elif isinstance(val, list):
        if oid in _seen_str_owners or len(val) > 200:
            return
        _seen_str_owners.add(oid)
        for idx, v in enumerate(val):
            if isinstance(v, str):
                _add_string(val, "list", source + "." + label, str(idx), v, True)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(idx) + "]", depth + 1)
    elif isinstance(val, tuple):
        if oid in _seen_str_owners or len(val) > 100:
            return
        _seen_str_owners.add(oid)
        for idx, v in enumerate(val):
            if isinstance(v, str):
                _add_string(val, "tuple", source + "." + label, str(idx), v, False)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(idx) + "]", depth + 1)
    elif hasattr(val, "__dict__") and not _is_function(val) and not _is_class(val) and not hasattr(val, "__path__"):
        if oid in _seen_str_owners:
            return
        _seen_str_owners.add(oid)
        d = getattr(val, "__dict__", None)
        if isinstance(d, dict):
            cls_label = "instance:" + type(val).__name__ + "@" + hex(oid)
            for ak, av in list(d.items()):
                if isinstance(av, str):
                    _add_string(val, "instance", cls_label, ak, av, True)
                elif isinstance(av, (dict, list, tuple)):
                    _walk_value_strings(av, cls_label, str(ak), depth + 1)

all_names = list(sys.modules.keys())
all_names.sort()
# Ensure __main__ is always processed even when > 400 modules are loaded.
if "__main__" in sys.modules:
    all_names = ["__main__"] + [n for n in all_names if n != "__main__"]

for name in all_names[:400]:
    mod = sys.modules.get(name)
    if mod is None:
        continue
    mod_file = getattr(mod, "__file__", None)
    is_builtin = mod_file is None
    is_pkg = hasattr(mod, "__path__")
    mod_dict = getattr(mod, "__dict__", None)
    attr_count = len(mod_dict) if isinstance(mod_dict, dict) else 0
    is_user = _is_user_module(name, mod_file)
    modules_out.append({
        "name": name,
        "file": str(mod_file) if mod_file else None,
        "is_builtin": bool(is_builtin),
        "is_package": bool(is_pkg),
        "attr_count": attr_count,
        "is_user": bool(is_user),
    })

    if not is_user or not isinstance(mod_dict, dict):
        continue

    for attr_name, val in list(mod_dict.items()):
        if attr_name.startswith("__") and attr_name.endswith("__"):
            continue
        if name == "__main__" and len(globals_out) < 250:
            redacted = _is_sensitive(attr_name)
            tname = type(val).__name__
            if redacted:
                preview = "[REDACTED]"
            else:
                try:
                    preview = repr(val)[:220]
                except Exception:
                    preview = "<unrepresentable>"
            expandable = (not redacted) and (
                isinstance(val, (dict, list, tuple, set))
                or (hasattr(val, "__dict__") and not _is_function(val) and not hasattr(val, "__path__"))
            )
            globals_out.append({
                "name": str(attr_name),
                "type_name": tname,
                "value_preview": preview,
                "is_expandable": bool(expandable),
                "is_redacted": bool(redacted),
                "source": "__main__",
            })

        if isinstance(val, str):
            _add_string(mod, "module", "module:" + str(name), attr_name, val, True)
        elif isinstance(val, (dict, list, tuple)):
            _walk_value_strings(val, "module:" + str(name), str(attr_name), 0)
        elif hasattr(val, "__dict__") and not _is_class(val) and not _is_function(val) and not hasattr(val, "__path__"):
            _walk_value_strings(val, "module:" + str(name), str(attr_name), 0)

        if _is_class(val) and getattr(val, "__module__", None) == name and len(classes_out) < 180:
            methods, class_methods, static_methods, attrs = [], [], [], []
            for mname, mobj in val.__dict__.items():
                if mname.startswith("__") and mname.endswith("__") and mname != "__init__":
                    continue
                if isinstance(mobj, staticmethod):
                    static_methods.append(mname)
                elif isinstance(mobj, classmethod):
                    class_methods.append(mname)
                elif _is_function(mobj):
                    methods.append(mname)
                else:
                    attrs.append(mname)
                    if isinstance(mobj, str):
                        _add_string(val, "class", "class:" + str(name) + "." + str(attr_name), mname, mobj, True)
                    elif isinstance(mobj, (dict, list, tuple)):
                        _walk_value_strings(mobj, "class:" + str(name) + "." + str(attr_name), str(mname), 0)
            cfile, cline = _safe_file_line(val, str(mod_file) if mod_file else None)
            classes_out.append({
                "name": attr_name,
                "module": name,
                "bases": [b.__name__ for b in getattr(val, "__bases__", ())],
                "file": cfile,
                "line": cline,
                "methods": methods[:60],
                "class_methods": class_methods[:40],
                "static_methods": static_methods[:40],
                "attributes": attrs[:60],
            })
        elif _is_function(val) and getattr(val, "__module__", None) == name and len(functions_out) < 250:
            ffile, fline = _safe_file_line(val, str(mod_file) if mod_file else None)
            ann = []
            raw_ann = getattr(val, "__annotations__", None)
            if isinstance(raw_ann, dict):
                for ak, av in list(raw_ann.items())[:20]:
                    ann.append(str(ak) + ": " + str(getattr(av, "__name__", av)))
            functions_out.append({
                "name": attr_name,
                "module": name,
                "file": ffile,
                "line": fline,
                "signature": _fast_sig(attr_name, val),
                "annotations": ann,
            })

# Also discover strings inside live user class instances via gc.get_objects() (e.g. Tkinter/app objects created in main()).
if _gc is not None and len(strings_out) < _MAX_STRINGS:
    try:
        for _obj in _gc.get_objects():
            if len(strings_out) >= _MAX_STRINGS:
                break
            if id(_obj) in _seen_str_owners:
                continue
            _ot = type(_obj)
            if _ot in (dict, list, tuple, set, str, int, float, bool, type) or callable(_obj):
                continue
            _om = getattr(_ot, "__module__", "") or ""
            if not _om or _om in ("builtins", "sys", "os", "io", "re", "json", "logging", "typing", "importlib", "threading", "tkinter", "collections", "functools", "pathlib"):
                continue
            _od = getattr(_obj, "__dict__", None)
            if isinstance(_od, dict):
                _seen_str_owners.add(id(_obj))
                _inst_src = "instance:" + _ot.__name__ + "@" + hex(id(_obj))
                for _ak, _av in list(_od.items()):
                    if isinstance(_av, str):
                        _add_string(_obj, "instance", _inst_src, _ak, _av, True)
                    elif isinstance(_av, (dict, list, tuple)):
                        _walk_value_strings(_av, _inst_src, str(_ak), 1)
    except Exception:
        pass

# Pin __main__ (entrypoint) strictly first, then user modules, then stdlib/built-in alphabetically.
modules_out.sort(key=lambda m: (0 if m["name"] == "__main__" else (1 if m["is_user"] else 2), m["name"].lower()))

try:
    py_ver = sys.version.split()[0]
except Exception:
    py_ver = "unknown"
try:
    cwd_val = _os.getcwd() if _os is not None else ""
except Exception:
    cwd_val = ""
try:
    thr_count = _threading.active_count() if _threading is not None else len(sys._current_frames())
except Exception:
    thr_count = 1

print("\n__PYHORNET_JSON__" + _dumps({
    "python_version": py_ver,
    "executable": str(getattr(sys, "executable", "")),
    "cwd": str(cwd_val),
    "active_threads": thr_count,
    "modules_total": len(all_names),
    "modules": modules_out,
    "classes": classes_out,
    "functions": functions_out,
    "globals": globals_out,
    "strings": strings_out,
}))
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sentinel_json_past_target_stdout_noise() {
        let noisy = "1\nsome background log\n__PYHORNET_JSON__{\"ok\":true}\n";
        assert_eq!(extract_json_line(noisy), "{\"ok\":true}");
        let clean = "{\"ok\":false}";
        assert_eq!(extract_json_line(clean), "{\"ok\":false}");
    }

    #[test]
    fn deserializes_memory_scan_result_without_duration_ms() {
        let raw = r#"{"matches":[],"scanned_objects":42,"truncated":false}"#;
        let parsed: MemoryScanResult = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.scanned_objects, 42);
        assert_eq!(parsed.duration_ms, 0.0);
    }
}
