pub mod manager;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use pyhornet_core::auth::launch_args_authorization;
use pyhornet_core::debugger::{
    BreakpointSpec, DebugCapabilities, DebugExceptionInfo, DebugMode, DebugOutputLine,
    DebugSessionInfo, DebugSessionStatus, DebugTargetKind, EvaluateResult, InstrumentationLevel,
    StackFrameInfo, VariableModificationResult, VariableNode,
};
use pyhornet_core::{PyHornetError, Result};
use serde::Deserialize;
use serde_json::{json, Value};

pub use manager::DebugService;

const MAX_OUTPUT_LINES: usize = 2000;
#[cfg(windows)]
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

#[derive(Debug, Deserialize)]
struct ReadyBanner {
    pyhornet_dap_ready: bool,
    backend: String,
    host: String,
    port: u16,
}

/// Thread-safe ring buffer of output lines with monotonic total counter for incremental polling.
#[derive(Debug, Default)]
pub(crate) struct OutputRing {
    lines: VecDeque<DebugOutputLine>,
    total_written: usize,
    open_stream_line: HashMap<String, usize>,
}

impl OutputRing {
    pub fn push(&mut self, stream: &str, text: String) {
        self.open_stream_line.remove(stream);
        if self.lines.len() >= MAX_OUTPUT_LINES {
            self.lines.pop_front();
            self.shift_open_indices();
        }
        self.lines.push_back(DebugOutputLine {
            stream: stream.to_string(),
            text,
            timestamp: Utc::now().to_rfc3339(),
        });
        self.total_written += 1;
    }

    /// Append raw stream output (which may arrive as partial writes like `"hello"`, `" "`, `"world\n"`).
    /// Complete lines are committed on `\n`; incomplete trailing fragments merge into the active line.
    pub fn append_chunk(&mut self, stream: &str, chunk: &str) {
        let normalized = chunk.replace("\r\n", "\n").replace('\r', "\n");
        let mut parts = normalized.split('\n').peekable();
        while let Some(part) = parts.next() {
            let has_newline = parts.peek().is_some();
            if !part.is_empty() {
                if let Some(&idx) = self.open_stream_line.get(stream)
                    && let Some(line) = self.lines.get_mut(idx)
                {
                    line.text.push_str(part);
                } else {
                    if self.lines.len() >= MAX_OUTPUT_LINES {
                        self.lines.pop_front();
                        self.shift_open_indices();
                    }
                    let idx = self.lines.len();
                    self.lines.push_back(DebugOutputLine {
                        stream: stream.to_string(),
                        text: part.to_string(),
                        timestamp: Utc::now().to_rfc3339(),
                    });
                    self.total_written += 1;
                    if !has_newline {
                        self.open_stream_line.insert(stream.to_string(), idx);
                    }
                }
            }
            if has_newline {
                self.open_stream_line.remove(stream);
            }
        }
    }

    fn shift_open_indices(&mut self) {
        self.open_stream_line.retain(|_, idx| {
            if *idx == 0 {
                false
            } else {
                *idx -= 1;
                true
            }
        });
    }

    pub fn all(&self) -> (Vec<DebugOutputLine>, usize) {
        (self.lines.iter().cloned().collect(), self.total_written)
    }

    pub fn since(&self, since_count: usize) -> (Vec<DebugOutputLine>, usize) {
        // If the cursor matches total_written but the last line is still receiving partial chunks,
        // wait until a newline or return the tail line cleanly on explicit refresh.
        if since_count >= self.total_written {
            return (Vec::new(), self.total_written);
        }
        let available_start = self.total_written.saturating_sub(self.lines.len());
        let skip = since_count.saturating_sub(available_start);
        let slice = self.lines.iter().skip(skip).cloned().collect();
        (slice, self.total_written)
    }
}

pub(crate) fn push_output_line(buf: &Arc<Mutex<OutputRing>>, stream: &str, text: String) {
    if let Ok(mut guard) = buf.lock() {
        guard.push(stream, text);
    }
}

pub(crate) fn append_output_chunk(buf: &Arc<Mutex<OutputRing>>, stream: &str, chunk: &str) {
    if let Ok(mut guard) = buf.lock() {
        guard.append_chunk(stream, chunk);
    }
}

/// Live DAP event state updated immediately by the background DAP reader thread.
#[derive(Debug, Default)]
struct DapLiveState {
    status: Option<DebugSessionStatus>,
    stop_reason: Option<String>,
    active_thread_id: Option<i64>,
    last_exception: Option<DebugExceptionInfo>,
    events: VecDeque<Value>,
}

/// Non-blocking Debug Adapter Protocol (DAP) client over local TCP (`Content-Length` framing).
///
/// Uses a dedicated background reader thread so requests never block waiting for `stopped`
/// events and incoming events (`stopped`, `output`, `terminated`) update session state in real time.
pub struct DapClient {
    writer: TcpStream,
    seq: i64,
    pending_responses: Arc<Mutex<HashMap<i64, mpsc::Sender<Value>>>>,
    live: Arc<(Mutex<DapLiveState>, Condvar)>,
}

impl DapClient {
    pub fn connect(host: &str, port: u16) -> Result<Self> {
        Self::connect_with_sinks(host, port, None, None)
    }

    pub(crate) fn connect_with_sinks(
        host: &str,
        port: u16,
        output_sink: Option<Arc<Mutex<OutputRing>>>,
        exception_sink: Option<Arc<Mutex<Vec<DebugExceptionInfo>>>>,
    ) -> Result<Self> {
        let stream = TcpStream::connect((host, port)).map_err(|e| {
            PyHornetError::Debugger(format!("failed to connect to DAP {host}:{port}: {e}"))
        })?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        // Reader thread blocks cleanly waiting for async events; no artificial 10s read timeout!
        let mut reader = stream.try_clone()?;
        reader.set_read_timeout(None)?;

        let pending_responses: Arc<Mutex<HashMap<i64, mpsc::Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let live: Arc<(Mutex<DapLiveState>, Condvar)> =
            Arc::new((Mutex::new(DapLiveState::default()), Condvar::new()));

        let resp_map = pending_responses.clone();
        let live_bg = live.clone();

        thread::spawn(move || {
            loop {
                match read_dap_message(&mut reader) {
                    Ok(msg) => match msg.get("type").and_then(|v| v.as_str()) {
                        Some("response") => {
                            if let Some(req_seq) = msg.get("request_seq").and_then(|v| v.as_i64())
                                && let Ok(mut map) = resp_map.lock()
                                && let Some(tx) = map.remove(&req_seq)
                            {
                                let _ = tx.send(msg);
                            }
                        }
                        Some("event") => {
                            let ev_name =
                                msg.get("event").and_then(|v| v.as_str()).unwrap_or("");
                            let (lock, cvar) = &*live_bg;
                            if let Ok(mut st) = lock.lock() {
                                match ev_name {
                                    "stopped" => {
                                        st.status = Some(DebugSessionStatus::Paused);
                                        st.stop_reason = msg
                                            .pointer("/body/reason")
                                            .and_then(|v| v.as_str())
                                            .map(String::from);
                                        st.active_thread_id = msg
                                            .pointer("/body/threadId")
                                            .and_then(|v| v.as_i64());
                                        if st.stop_reason.as_deref() == Some("exception") {
                                            let exc = DebugExceptionInfo {
                                                exc_type: msg
                                                    .pointer("/body/exceptionType")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("Exception")
                                                    .to_string(),
                                                message: msg
                                                    .pointer("/body/exceptionMessage")
                                                    .and_then(|v| v.as_str())
                                                    .or_else(|| {
                                                        msg.pointer("/body/description")
                                                            .and_then(|v| v.as_str())
                                                    })
                                                    .unwrap_or("")
                                                    .to_string(),
                                                traceback: msg
                                                    .pointer("/body/text")
                                                    .and_then(|v| v.as_str())
                                                    .map(String::from),
                                                file: None,
                                                line: None,
                                                timestamp: Utc::now().to_rfc3339(),
                                            };
                                            st.last_exception = Some(exc.clone());
                                            if let Some(ref ex_sink) = exception_sink
                                                && let Ok(mut eg) = ex_sink.lock()
                                            {
                                                eg.push(exc);
                                            }
                                        }
                                    }
                                    "continued" => {
                                        st.status = Some(DebugSessionStatus::Running);
                                        st.stop_reason = None;
                                    }
                                    "terminated" | "exited" => {
                                        st.status = Some(DebugSessionStatus::Terminated);
                                        st.stop_reason = Some("terminated".to_string());
                                    }
                                    "output" => {
                                        let cat = msg
                                            .pointer("/body/category")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("stdout");
                                        let raw_text = msg
                                            .pointer("/body/output")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("");
                                        if !raw_text.is_empty()
                                            && let Some(ref out_sink) = output_sink
                                        {
                                            append_output_chunk(out_sink, cat, raw_text);
                                        }
                                        if let Some(exc_type) = msg
                                            .pointer("/body/exceptionType")
                                            .and_then(|v| v.as_str())
                                        {
                                            let exc = DebugExceptionInfo {
                                                exc_type: exc_type.to_string(),
                                                message: msg
                                                    .pointer("/body/exceptionMessage")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("")
                                                    .to_string(),
                                                traceback: msg
                                                    .pointer("/body/traceback")
                                                    .and_then(|v| v.as_str())
                                                    .map(String::from),
                                                file: msg
                                                    .pointer("/body/file")
                                                    .and_then(|v| v.as_str())
                                                    .map(String::from),
                                                line: msg
                                                    .pointer("/body/line")
                                                    .and_then(|v| v.as_u64())
                                                    .map(|l| l as u32),
                                                timestamp: Utc::now().to_rfc3339(),
                                            };
                                            st.last_exception = Some(exc.clone());
                                            if let Some(ref ex_sink) = exception_sink
                                                && let Ok(mut eg) = ex_sink.lock()
                                            {
                                                eg.push(exc);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                                if st.events.len() >= 256 {
                                    st.events.pop_front();
                                }
                                st.events.push_back(msg);
                                cvar.notify_all();
                            }
                        }
                        _ => {}
                    },
                    Err(_) => {
                        let (lock, cvar) = &*live_bg;
                        if let Ok(mut st) = lock.lock() {
                            if !matches!(
                                st.status,
                                Some(DebugSessionStatus::Stopped | DebugSessionStatus::Terminated)
                            ) {
                                st.status = Some(DebugSessionStatus::Terminated);
                                st.stop_reason = Some("terminated".to_string());
                            }
                            st.events.push_back(json!({
                                "type": "event",
                                "event": "terminated",
                                "body": {}
                            }));
                            cvar.notify_all();
                        }
                        if let Ok(mut map) = resp_map.lock() {
                            map.clear();
                        }
                        break;
                    }
                }
            }
        });

        Ok(Self {
            writer: stream,
            seq: 1,
            pending_responses,
            live,
        })
    }

    pub fn send_request(&mut self, command: &str, arguments: Value) -> Result<Value> {
        let req_seq = self.seq;
        self.seq += 1;
        let (tx, rx) = mpsc::channel();
        if let Ok(mut map) = self.pending_responses.lock() {
            map.insert(req_seq, tx);
        }

        let payload = json!({
            "seq": req_seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        });
        if let Err(e) = write_dap_message(&mut self.writer, &payload) {
            if let Ok(mut map) = self.pending_responses.lock() {
                map.remove(&req_seq);
            }
            return Err(e);
        }

        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(resp) => Ok(resp),
            Err(_) => {
                if let Ok(mut map) = self.pending_responses.lock() {
                    map.remove(&req_seq);
                }
                Err(PyHornetError::Debugger(format!(
                    "did not receive DAP response for '{command}'"
                )))
            }
        }
    }

    /// Wait up to `timeout` until an event with name `event_name` (or `terminated`) arrives.
    pub fn wait_for_event_timeout(&mut self, event_name: &str, timeout: Duration) -> Result<Value> {
        let deadline = Instant::now() + timeout;
        let (lock, cvar) = &*self.live;
        let mut st = lock
            .lock()
            .map_err(|_| PyHornetError::Debugger("DAP live lock poisoned".to_string()))?;

        loop {
            if let Some(pos) = st.events.iter().position(|e| {
                let name = e.get("event").and_then(|v| v.as_str()).unwrap_or("");
                name == event_name || name == "terminated"
            }) {
                return Ok(st.events.remove(pos).unwrap());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(PyHornetError::Debugger(format!(
                    "timed out waiting for DAP event '{event_name}'"
                )));
            }
            let (guard, _) = cvar
                .wait_timeout(st, deadline - now)
                .map_err(|_| PyHornetError::Debugger("DAP condvar wait failed".to_string()))?;
            st = guard;
        }
    }

    pub fn wait_for_event(&mut self, event_name: &str) -> Result<Value> {
        self.wait_for_event_timeout(event_name, Duration::from_secs(10))
    }

    pub(crate) fn clear_pending_stopped_events(&self) {
        let (lock, _) = &*self.live;
        if let Ok(mut st) = lock.lock() {
            st.events.retain(|e| {
                e.get("event").and_then(|v| v.as_str()) != Some("stopped")
            });
        }
    }

    pub(crate) fn mark_running(&self) {
        let (lock, _) = &*self.live;
        if let Ok(mut st) = lock.lock() {
            st.status = Some(DebugSessionStatus::Running);
            st.stop_reason = None;
        }
    }

    pub(crate) fn sync_into(&self, info: &mut DebugSessionInfo) {
        let (lock, _) = &*self.live;
        if let Ok(st) = lock.lock() {
            if let Some(ref status) = st.status {
                info.status = status.clone();
            }
            if st.stop_reason.is_some() {
                info.stop_reason = st.stop_reason.clone();
            } else if info.status == DebugSessionStatus::Running {
                info.stop_reason = None;
            }
            if st.active_thread_id.is_some() {
                info.active_thread_id = st.active_thread_id;
            }
            if st.last_exception.is_some() {
                info.last_exception = st.last_exception.clone();
            }
        }
    }
}

/// Encode a JSON value using standard DAP `Content-Length` framing.
pub fn encode_dap_frame(message: &Value) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(message)?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut out = Vec::with_capacity(header.len() + body.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn write_dap_message<W: Write>(writer: &mut W, message: &Value) -> Result<()> {
    let frame = encode_dap_frame(message)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

pub fn read_dap_message<R: Read>(reader: &mut R) -> Result<Value> {
    let mut header_bytes = Vec::new();
    let mut byte = [0u8; 1];
    while !header_bytes.ends_with(b"\r\n\r\n") {
        reader.read_exact(&mut byte).map_err(|e| {
            PyHornetError::Debugger(format!("DAP stream closed while reading header: {e}"))
        })?;
        header_bytes.push(byte[0]);
        if header_bytes.len() > 8192 {
            return Err(PyHornetError::Debugger("DAP header too large".to_string()));
        }
    }
    let header = String::from_utf8_lossy(&header_bytes);
    let content_len = header
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .ok_or_else(|| {
            PyHornetError::Debugger("missing Content-Length in DAP header".to_string())
        })?;

    let mut body = vec![0u8; content_len];
    reader.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

pub(crate) fn spawn_line_reader<R: Read + Send + 'static>(
    reader: R,
    stream_name: &'static str,
    output: Arc<Mutex<OutputRing>>,
    exceptions: Arc<Mutex<Vec<DebugExceptionInfo>>>,
) {
    thread::spawn(move || {
        let mut buf_reader = BufReader::new(reader);
        let mut line = String::new();
        let mut traceback_acc: Vec<String> = Vec::new();
        let mut in_traceback = false;

        loop {
            line.clear();
            match buf_reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim_end_matches(['\r', '\n']).to_string();
                    push_output_line(&output, stream_name, trimmed.clone());

                    if stream_name == "stderr" {
                        if trimmed.starts_with("Traceback (most recent call last):") {
                            in_traceback = true;
                            traceback_acc.clear();
                            traceback_acc.push(trimmed);
                        } else if in_traceback {
                            traceback_acc.push(trimmed.clone());
                            if !trimmed.starts_with(' ') && !trimmed.is_empty() {
                                let (exc_type, message) = trimmed
                                    .split_once(':')
                                    .map(|(t, m)| (t.trim().to_string(), m.trim().to_string()))
                                    .unwrap_or_else(|| (trimmed.clone(), String::new()));
                                if let Ok(mut eg) = exceptions.lock() {
                                    eg.push(DebugExceptionInfo {
                                        exc_type,
                                        message,
                                        traceback: Some(traceback_acc.join("\n")),
                                        file: None,
                                        line: None,
                                        timestamp: Utc::now().to_rfc3339(),
                                    });
                                }
                                in_traceback = false;
                                traceback_acc.clear();
                            }
                        }
                    }
                }
            }
        }
    });
}

pub(crate) fn console_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NEW_CONSOLE);
    }
    cmd
}

/// Managed interactive Python debugging session backed by `pyhornet_agent` (DAP).
pub struct ManagedDebugSession {
    pub info: DebugSessionInfo,
    child: Child,
    client: DapClient,
    output: Arc<Mutex<OutputRing>>,
    exceptions: Arc<Mutex<Vec<DebugExceptionInfo>>>,
}

impl ManagedDebugSession {
    /// Launch `script_path` using `interpreter_path` and `python_agent_dir` in debug mode.
    pub fn launch(
        interpreter_path: &Path,
        python_agent_dir: &Path,
        script_path: &Path,
        instrumentation: InstrumentationLevel,
        stop_on_entry: bool,
        env_vars: &BTreeMap<String, String>,
    ) -> Result<Self> {
        Self::launch_extended(
            interpreter_path,
            python_agent_dir,
            script_path,
            &[],
            script_path.parent(),
            instrumentation,
            stop_on_entry,
            false,
            false,
            env_vars,
            DebugTargetKind::PythonScript,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn launch_extended(
        interpreter_path: &Path,
        python_agent_dir: &Path,
        script_path: &Path,
        script_args: &[String],
        working_dir: Option<&Path>,
        instrumentation: InstrumentationLevel,
        stop_on_entry: bool,
        break_on_exceptions: bool,
        use_external_console: bool,
        env_vars: &BTreeMap<String, String>,
        target_kind: DebugTargetKind,
    ) -> Result<Self> {
        if !interpreter_path.is_file() {
            return Err(PyHornetError::NotFound(interpreter_path.to_path_buf()));
        }
        if !script_path.is_file() {
            return Err(PyHornetError::NotFound(script_path.to_path_buf()));
        }

        let ready_file = std::env::temp_dir().join(format!(
            "pyhornet_dap_ready_{}.json",
            uuid::Uuid::new_v4()
        ));

        let mut cmd = if use_external_console {
            console_command(interpreter_path)
        } else {
            pyhornet_core::hidden_command(interpreter_path)
        };
        cmd.args(["-u", "-m", "pyhornet_agent.runner"])
            .arg(script_path)
            .arg("--debug")
            .arg("--ready-file")
            .arg(&ready_file);
        if stop_on_entry {
            cmd.arg("--stop-on-entry");
        }
        if !script_args.is_empty() {
            cmd.arg("--");
            cmd.args(script_args);
        }

        if let Some(dir) = working_dir {
            cmd.current_dir(dir);
        }

        let existing_pp = std::env::var("PYTHONPATH").unwrap_or_default();
        let combined_pp = if existing_pp.is_empty() {
            python_agent_dir.to_string_lossy().into_owned()
        } else {
            format!("{};{existing_pp}", python_agent_dir.display())
        };
        cmd.env("PYTHONPATH", combined_pp);
        cmd.env("PYTHONUNBUFFERED", "1");
        cmd.env("PYHORNET_FORCE_STDLIB_DAP", "1");
        cmd.env("PYHORNET_DEBUGGABLE", "1");
        for (k, v) in env_vars {
            cmd.env(k, v);
        }

        if use_external_console {
            cmd.stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
        } else {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        }

        let mut child = cmd.spawn().map_err(|e| {
            PyHornetError::Debugger(format!("failed to spawn managed Python debugger: {e}"))
        })?;
        let pid = child.id();

        let output = Arc::new(Mutex::new(OutputRing::default()));
        let exceptions = Arc::new(Mutex::new(Vec::new()));

        if !use_external_console {
            if let Some(stdout) = child.stdout.take() {
                spawn_line_reader(stdout, "stdout", output.clone(), exceptions.clone());
            }
            if let Some(stderr) = child.stderr.take() {
                spawn_line_reader(stderr, "stderr", output.clone(), exceptions.clone());
            }
        } else {
            push_output_line(
                &output,
                "debug",
                format!(
                    "Launched '{}' in external console window (PID {pid}); output mirrored below.",
                    script_path.display()
                ),
            );
        }

        // Wait up to 6 seconds for python-agent to write the DAP ready banner file.
        let deadline = Instant::now() + Duration::from_secs(6);
        let banner_raw = loop {
            if ready_file.is_file()
                && let Ok(raw) = fs::read_to_string(&ready_file)
                && !raw.trim().is_empty()
            {
                break raw;
            }
            if let Ok(Some(st)) = child.try_wait() {
                let _ = fs::remove_file(&ready_file);
                return Err(PyHornetError::Debugger(format!(
                    "Python debugger exited early with status {:?} before DAP ready signal",
                    st.code()
                )));
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&ready_file);
                return Err(PyHornetError::Debugger(
                    "Timed out waiting for python-agent DAP ready signal".to_string(),
                ));
            }
            thread::sleep(Duration::from_millis(25));
        };
        let _ = fs::remove_file(&ready_file);

        let banner: ReadyBanner = serde_json::from_str(banner_raw.trim()).map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            PyHornetError::Debugger(format!(
                "invalid DAP ready banner from python-agent ({banner_raw:?}): {e}"
            ))
        })?;
        if !banner.pyhornet_dap_ready {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PyHornetError::Debugger(
                "DAP agent reported not ready".to_string(),
            ));
        }

        // When using an external console, mirror DAP output events into Studio's OutputRing;
        // when integrated, stdout/stderr pipes already populate OutputRing so only capture exceptions.
        let dap_out_sink = if use_external_console {
            Some(output.clone())
        } else {
            None
        };
        let mut client = DapClient::connect_with_sinks(
            &banner.host,
            banner.port,
            dap_out_sink,
            Some(exceptions.clone()),
        )?;

        let init_resp = client.send_request(
            "initialize",
            json!({
                "clientID": "pyhornet",
                "clientName": "PyHornet",
                "adapterID": "python",
                "linesStartAt1": true,
                "columnsStartAt1": true,
                "pathFormat": "path"
            }),
        )?;
        if !init_resp
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Err(PyHornetError::Debugger("DAP initialize failed".to_string()));
        }
        let _ = client.wait_for_event_timeout("initialized", Duration::from_secs(3));

        if break_on_exceptions {
            let _ = client.send_request(
                "setExceptionBreakpoints",
                json!({ "filters": ["raised", "uncaught"] }),
            );
        }

        let auth = launch_args_authorization(script_args);
        let info = DebugSessionInfo {
            session_id: uuid::Uuid::new_v4().to_string(),
            target_path: script_path.to_string_lossy().into_owned(),
            target_kind,
            script_path: script_path.to_string_lossy().into_owned(),
            interpreter_path: interpreter_path.to_string_lossy().into_owned(),
            pid: Some(pid),
            dap_port: banner.port,
            adapter_backend: banner.backend,
            mode: DebugMode::FullDap,
            instrumentation,
            launch_args: script_args.to_vec(),
            working_dir: working_dir.map(|d| d.to_string_lossy().into_owned()),
            authorization: auth,
            capabilities: DebugCapabilities::full_dap(),
            status: DebugSessionStatus::Starting,
            stop_reason: None,
            active_thread_id: None,
            exit_code: None,
            attached: false,
            started_at: Utc::now().to_rfc3339(),
            last_exception: None,
        };

        Ok(Self {
            info,
            child,
            client,
            output,
            exceptions,
        })
    }

    pub fn output_lines(&self) -> Vec<DebugOutputLine> {
        self.output.lock().map(|g| g.all().0).unwrap_or_default()
    }

    pub fn output_since(&self, since_count: usize) -> (Vec<DebugOutputLine>, usize) {
        self.output
            .lock()
            .map(|g| g.since(since_count))
            .unwrap_or_default()
    }

    pub fn exceptions(&self) -> Vec<DebugExceptionInfo> {
        self.exceptions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Sync latest async DAP events and child process exit status without blocking.
    pub fn refresh_state(&mut self) {
        self.client.sync_into(&mut self.info);
        if let Ok(Some(status)) = self.child.try_wait() {
            self.info.exit_code = status.code();
            if !matches!(
                self.info.status,
                DebugSessionStatus::Stopped | DebugSessionStatus::Terminated
            ) {
                self.info.status = DebugSessionStatus::Terminated;
                self.info.stop_reason = Some("terminated".to_string());
            }
        }
    }

    pub fn set_breakpoints(&mut self, file: &Path, bps: &[BreakpointSpec]) -> Result<Value> {
        let arr: Vec<Value> = bps
            .iter()
            .filter(|b| b.enabled)
            .map(|b| {
                json!({
                    "line": b.line,
                    "condition": b.condition,
                    "hitCondition": b.hit_condition,
                    "logMessage": b.log_message,
                })
            })
            .collect();
        self.client.send_request(
            "setBreakpoints",
            json!({
                "source": { "path": file.to_string_lossy() },
                "breakpoints": arr
            }),
        )
    }

    pub fn set_exception_breakpoints(&mut self, enabled: bool) -> Result<Value> {
        let filters = if enabled {
            vec!["raised", "uncaught"]
        } else {
            Vec::new()
        };
        self.client
            .send_request("setExceptionBreakpoints", json!({ "filters": filters }))
    }

    pub fn configuration_done(&mut self) -> Result<()> {
        self.client.mark_running();
        self.client.send_request("configurationDone", json!({}))?;
        self.info.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn wait_until_stopped(&mut self) -> Result<Value> {
        self.wait_until_stopped_timeout(Duration::from_secs(10))
    }

    pub fn wait_until_stopped_timeout(&mut self, timeout: Duration) -> Result<Value> {
        let ev = self.client.wait_for_event_timeout("stopped", timeout)?;
        self.refresh_state();
        Ok(ev)
    }

    pub fn stack_trace(&mut self) -> Result<Vec<StackFrameInfo>> {
        self.refresh_state();
        let tid = self.info.active_thread_id.unwrap_or(1);
        let resp = self
            .client
            .send_request("stackTrace", json!({ "threadId": tid }))?;
        let frames = resp
            .pointer("/body/stackFrames")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(frames
            .into_iter()
            .map(|f| StackFrameInfo {
                id: f.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
                name: f
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("<frame>")
                    .to_string(),
                module: f
                    .pointer("/source/name")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                file: f
                    .pointer("/source/path")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                line: f.get("line").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                column: f.get("column").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                thread_id: tid,
            })
            .collect())
    }

    pub fn variables_for_frame(&mut self, frame_id: i64) -> Result<Vec<VariableNode>> {
        let scopes_resp = self
            .client
            .send_request("scopes", json!({ "frameId": frame_id }))?;
        let scopes = scopes_resp
            .pointer("/body/scopes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut all = Vec::new();
        for scope in scopes {
            let scope_name = scope
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Locals")
                .to_string();
            let vref = scope
                .get("variablesReference")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if vref == 0 {
                continue;
            }
            let vars = self.expand_variables(vref, &scope_name)?;
            all.extend(vars);
        }
        Ok(all)
    }

    pub fn expand_variables(
        &mut self,
        variables_reference: i64,
        scope: &str,
    ) -> Result<Vec<VariableNode>> {
        let resp = self.client.send_request(
            "variables",
            json!({ "variablesReference": variables_reference }),
        )?;
        let vars = resp
            .pointer("/body/variables")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(vars
            .into_iter()
            .map(|v| {
                let child_ref = v
                    .get("variablesReference")
                    .and_then(|n| n.as_i64())
                    .unwrap_or(0);
                VariableNode {
                    name: v
                        .get("name")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string(),
                    value: v
                        .get("value")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .to_string(),
                    var_type: v
                        .get("type")
                        .and_then(|s| s.as_str())
                        .unwrap_or("object")
                        .to_string(),
                    object_id: v
                        .get("memoryReference")
                        .and_then(|s| s.as_str())
                        .map(String::from),
                    scope: scope.to_string(),
                    parent_variables_reference: variables_reference,
                    variables_reference: child_ref,
                    expandable: child_ref > 0,
                }
            })
            .collect())
    }

    pub fn set_variable(
        &mut self,
        variables_reference: i64,
        name: &str,
        value_expr: &str,
    ) -> Result<VariableModificationResult> {
        let resp = self.client.send_request(
            "setVariable",
            json!({
                "variablesReference": variables_reference,
                "name": name,
                "value": value_expr
            }),
        )?;
        let ok = resp
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Ok(VariableModificationResult {
            succeeded: ok,
            new_value: resp
                .pointer("/body/value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            var_type: resp
                .pointer("/body/type")
                .and_then(|v| v.as_str())
                .map(String::from),
            error: if ok {
                None
            } else {
                resp.get("message")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            },
        })
    }

    pub fn evaluate(&mut self, expression: &str, frame_id: i64) -> Result<EvaluateResult> {
        let resp = self.client.send_request(
            "evaluate",
            json!({
                "expression": expression,
                "frameId": frame_id,
                "context": "repl"
            }),
        )?;
        if !resp
            .get("success")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let msg = resp
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("evaluation failed");
            return Err(PyHornetError::Debugger(msg.to_string()));
        }
        Ok(EvaluateResult {
            result: resp
                .pointer("/body/result")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            var_type: resp
                .pointer("/body/type")
                .and_then(|v| v.as_str())
                .map(String::from),
            variables_reference: resp
                .pointer("/body/variablesReference")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
        })
    }

    pub fn continue_execution(&mut self) -> Result<()> {
        let tid = self.info.active_thread_id.unwrap_or(1);
        self.client.clear_pending_stopped_events();
        self.client.mark_running();
        self.client
            .send_request("continue", json!({ "threadId": tid }))?;
        self.info.status = DebugSessionStatus::Running;
        self.info.stop_reason = None;
        Ok(())
    }

    pub fn step_over(&mut self) -> Result<()> {
        let tid = self.info.active_thread_id.unwrap_or(1);
        self.client.clear_pending_stopped_events();
        self.client.mark_running();
        self.client
            .send_request("next", json!({ "threadId": tid }))?;
        self.info.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn step_into(&mut self) -> Result<()> {
        let tid = self.info.active_thread_id.unwrap_or(1);
        self.client.clear_pending_stopped_events();
        self.client.mark_running();
        self.client
            .send_request("stepIn", json!({ "threadId": tid }))?;
        self.info.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn step_out(&mut self) -> Result<()> {
        let tid = self.info.active_thread_id.unwrap_or(1);
        self.client.clear_pending_stopped_events();
        self.client.mark_running();
        self.client
            .send_request("stepOut", json!({ "threadId": tid }))?;
        self.info.status = DebugSessionStatus::Running;
        Ok(())
    }

    pub fn pause(&mut self) -> Result<()> {
        let tid = self.info.active_thread_id.unwrap_or(1);
        self.client
            .send_request("pause", json!({ "threadId": tid }))?;
        Ok(())
    }

    pub fn stop(mut self) -> Result<()> {
        let _ = self
            .client
            .send_request("disconnect", json!({ "terminateDebuggee": true }));
        let _ = self.child.kill();
        if let Ok(st) = self.child.wait() {
            self.info.exit_code = st.code();
        }
        self.info.status = DebugSessionStatus::Stopped;
        Ok(())
    }
}

/// Locate the `python-agent` directory relative to installed config, executable location, or workspace.
pub fn locate_python_agent_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("PYHORNET_AGENT_DIR") {
        let p = PathBuf::from(env_dir);
        if p.join("pyhornet_agent").is_dir() {
            return Some(p);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        if let Some(install_root) = dir.parent() {
            let cfg_path = install_root.join("config").join("pyhornet.json");
            if let Ok(raw) = std::fs::read_to_string(&cfg_path)
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                && let Some(agent) = val.get("python_agent_dir").and_then(|v| v.as_str())
            {
                candidates.push(PathBuf::from(agent));
            }
        }
        for anc in dir.ancestors().take(7) {
            candidates.push(anc.join("python-agent"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(5) {
            candidates.push(anc.join("python-agent"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.join("pyhornet_agent").is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn encodes_and_reads_dap_content_length_frame() {
        let msg = json!({"seq": 1, "type": "request", "command": "initialize"});
        let frame = encode_dap_frame(&msg).unwrap();
        let mut cursor = Cursor::new(frame);
        let decoded = read_dap_message(&mut cursor).unwrap();
        assert_eq!(decoded, msg);
    }
}
