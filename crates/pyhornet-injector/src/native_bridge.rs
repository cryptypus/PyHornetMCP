//! Native Windows `executor.dll` bridge for executing Python code inside any
//! `--debuggable` Python process (standalone `python.exe`, PyInstaller `.exe`,
//! or embedded Python runtime) without requiring `pyhornet_agent` to be preloaded.

use std::ffi::{c_void, CString};
use std::fs;
use std::mem::{size_of, transmute};
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use pyhornet_core::process::Architecture;
use pyhornet_core::{PyHornetError, Result};
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND,
    ERROR_INVALID_PARAMETER, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};

use crate::ExecutionResult;

pub const EXECUTOR_DLL_NAME: &str = "executor.dll";
const PIPE_PROTOCOL_VERSION: u32 = 1;
const MAX_PIPE_FRAME_BYTES: usize = 64 * 1024;
const REMOTE_LOAD_TIMEOUT_MS: u32 = 10_000;

#[derive(Debug, Serialize)]
struct PipeExecRequest {
    version: u32,
    command: &'static str,
    script_path: String,
    python_dll: String,
}

#[derive(Debug, Deserialize)]
struct PipeExecResponse {
    status: String,
    error_code: Option<String>,
    message: String,
}

#[derive(Debug, Deserialize)]
struct CapturedPythonResult {
    ok: bool,
    stdout: String,
    stderr: String,
    return_value: Option<String>,
    exception_type: Option<String>,
    exception_message: Option<String>,
    traceback: Option<String>,
    duration_ms: f64,
    timestamp: String,
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(raw))
        }
    }

    fn as_raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct RemoteAllocation {
    process: HANDLE,
    address: *mut c_void,
    release_on_drop: bool,
}

impl RemoteAllocation {
    fn alloc(process: HANDLE, size: usize) -> Result<Self> {
        let address = unsafe {
            VirtualAllocEx(
                process,
                ptr::null(),
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if address.is_null() {
            return Err(PyHornetError::WindowsApi {
                api: "VirtualAllocEx",
                code: unsafe { GetLastError() },
            });
        }
        Ok(Self {
            process,
            address,
            release_on_drop: true,
        })
    }

    fn as_ptr(&self) -> *mut c_void {
        self.address
    }

    fn disarm(&mut self) {
        self.release_on_drop = false;
    }
}

impl Drop for RemoteAllocation {
    fn drop(&mut self) {
        if self.release_on_drop && !self.address.is_null() {
            unsafe {
                VirtualFreeEx(self.process, self.address, 0, MEM_RELEASE);
            }
        }
    }
}

const fn current_architecture() -> Architecture {
    #[cfg(target_arch = "x86_64")]
    {
        Architecture::X64
    }
    #[cfg(target_arch = "x86")]
    {
        Architecture::X86
    }
    #[cfg(target_arch = "aarch64")]
    {
        Architecture::Arm64
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")))]
    {
        Architecture::Unknown
    }
}

/// Locate `executor.dll` next to the running binary or inside the workspace target directories.
pub fn locate_executor_dll() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("PYHORNET_EXECUTOR_DLL") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(EXECUTOR_DLL_NAME));
        for anc in dir.ancestors().take(8) {
            candidates.push(anc.join(EXECUTOR_DLL_NAME));
            candidates.push(anc.join("target").join("release").join(EXECUTOR_DLL_NAME));
            candidates.push(anc.join("target").join("debug").join(EXECUTOR_DLL_NAME));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            candidates.push(anc.join(EXECUTOR_DLL_NAME));
            candidates.push(anc.join("target").join("release").join(EXECUTOR_DLL_NAME));
            candidates.push(anc.join("target").join("debug").join(EXECUTOR_DLL_NAME));
        }
    }

    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(clean_absolute_path)
}

fn clean_absolute_path(path: PathBuf) -> PathBuf {
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    let s = canonical.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        canonical
    }
}

fn encode_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn is_executor_loaded(pid: u32) -> Result<bool> {
    let detail = pyhornet_process::get_process_detail(pid, false)?;
    Ok(detail
        .modules
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(EXECUTOR_DLL_NAME)))
}

/// Ensure `executor.dll` is loaded into an already-authorized `--debuggable` Python process.
pub fn ensure_executor_loaded(pid: u32) -> Result<()> {
    let target_arch = pyhornet_process::query_process_architecture(pid)?;
    let self_arch = current_architecture();
    if target_arch != self_arch {
        return Err(PyHornetError::Runtime(format!(
            "Architecture mismatch for PID {pid}: PyHornet is {self_arch}, target process is {target_arch}."
        )));
    }

    if is_executor_loaded(pid)? {
        return Ok(());
    }

    let dll_path = locate_executor_dll().ok_or_else(|| {
        PyHornetError::Runtime(
            "Unable to locate executor.dll for native in-process Python execution. Build the executor crate or place executor.dll next to PyHornet."
                .to_string(),
        )
    })?;

    inject_dll(pid, &dll_path)
}

fn inject_dll(pid: u32, dll_path: &Path) -> Result<()> {
    let dll_str = dll_path.to_str().ok_or_else(|| {
        PyHornetError::Runtime("executor.dll path is not valid UTF-8".to_string())
    })?;
    let wide_path = encode_wide_null(dll_str);
    let byte_len = wide_path.len() * size_of::<u16>();

    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ;

    let raw_proc = unsafe { OpenProcess(access, 0, pid) };
    let process = OwnedHandle::new(raw_proc).ok_or_else(|| {
        let code = unsafe { GetLastError() };
        match code {
            ERROR_INVALID_PARAMETER => PyHornetError::ProcessNotFound(pid),
            ERROR_ACCESS_DENIED => PyHornetError::AccessDenied { pid, code },
            _ => PyHornetError::WindowsApi {
                api: "OpenProcess",
                code,
            },
        }
    })?;

    let mut remote_mem = RemoteAllocation::alloc(process.as_raw(), byte_len)?;
    let mut written: usize = 0;
    let ok = unsafe {
        WriteProcessMemory(
            process.as_raw(),
            remote_mem.as_ptr(),
            wide_path.as_ptr().cast(),
            byte_len,
            &mut written,
        )
    };
    if ok == 0 || written != byte_len {
        return Err(PyHornetError::WindowsApi {
            api: "WriteProcessMemory",
            code: unsafe { GetLastError() },
        });
    }

    let load_library_w = resolve_load_library_w()?;
    let raw_thread = unsafe {
        CreateRemoteThread(
            process.as_raw(),
            ptr::null(),
            0,
            Some(load_library_w),
            remote_mem.as_ptr(),
            0,
            ptr::null_mut(),
        )
    };
    let thread = OwnedHandle::new(raw_thread).ok_or_else(|| PyHornetError::WindowsApi {
        api: "CreateRemoteThread",
        code: unsafe { GetLastError() },
    })?;

    let wait_status = unsafe { WaitForSingleObject(thread.as_raw(), REMOTE_LOAD_TIMEOUT_MS) };
    if wait_status == WAIT_TIMEOUT {
        remote_mem.disarm();
        return Err(PyHornetError::Runtime(format!(
            "Timed out waiting for executor.dll to initialize in PID {pid}"
        )));
    }
    if wait_status != WAIT_OBJECT_0 {
        remote_mem.disarm();
        return Err(PyHornetError::WindowsApi {
            api: "WaitForSingleObject",
            code: unsafe { GetLastError() },
        });
    }
    drop(remote_mem);

    if !is_executor_loaded(pid)? {
        return Err(PyHornetError::Runtime(format!(
            "LoadLibraryW did not load '{}' into PID {pid}; verify matching architecture and permissions.",
            dll_path.display()
        )));
    }
    Ok(())
}

fn resolve_load_library_w() -> Result<unsafe extern "system" fn(*mut c_void) -> u32> {
    let k32 = encode_wide_null("kernel32.dll");
    let module = unsafe { GetModuleHandleW(k32.as_ptr()) };
    if module.is_null() {
        return Err(PyHornetError::WindowsApi {
            api: "GetModuleHandleW",
            code: unsafe { GetLastError() },
        });
    }
    let name = CString::new("LoadLibraryW").expect("static ASCII");
    let sym = unsafe { GetProcAddress(module, name.as_ptr().cast()) }.ok_or_else(|| {
        PyHornetError::WindowsApi {
            api: "GetProcAddress(LoadLibraryW)",
            code: unsafe { GetLastError() },
        }
    })?;
    Ok(unsafe { transmute(sym) })
}

/// Execute arbitrary Python code inside `pid` via `executor.dll` (`\\.\pipe\executor_<PID>`),
/// capturing stdout, stderr, return value, exceptions, and tracebacks using stdlib-only Python.
pub fn execute_via_native_pipe(
    pid: u32,
    python_dll: &str,
    code: &str,
    payload_id: Option<String>,
    timeout: Duration,
) -> Result<ExecutionResult> {
    ensure_executor_loaded(pid)?;

    let exec_id = uuid::Uuid::new_v4().to_string();
    let temp_dir = std::env::temp_dir();
    let script_path = clean_absolute_path(temp_dir.join(format!("pyhornet_exec_{exec_id}.py")));
    let result_path = clean_absolute_path(temp_dir.join(format!("pyhornet_exec_{exec_id}.json")));

    let wrapper = build_capture_wrapper(code, &result_path)?;
    fs::write(&script_path, wrapper)?;

    let req = PipeExecRequest {
        version: PIPE_PROTOCOL_VERSION,
        command: "execute_script",
        script_path: script_path.to_string_lossy().into_owned(),
        python_dll: python_dll.to_string(),
    };

    let pipe_res = send_pipe_request(pid, &req, timeout);
    let captured_raw = fs::read_to_string(&result_path).ok();
    let _ = fs::remove_file(&script_path);
    let _ = fs::remove_file(&result_path);

    let resp = pipe_res?;
    let preview: String = code.lines().next().unwrap_or("").chars().take(120).collect();

    if let Some(raw_json) = captured_raw
        && let Ok(cap) = serde_json::from_str::<CapturedPythonResult>(&raw_json)
    {
        return Ok(ExecutionResult {
            execution_id: exec_id,
            pid,
            timestamp: if cap.timestamp.is_empty() {
                Utc::now().to_rfc3339()
            } else {
                cap.timestamp
            },
            ok: cap.ok,
            stdout: cap.stdout,
            stderr: cap.stderr,
            return_value: cap.return_value,
            exception_type: cap.exception_type,
            exception_message: cap.exception_message,
            traceback: cap.traceback,
            duration_ms: cap.duration_ms,
            payload_id,
            code_preview: preview,
        });
    }

    if resp.status != "ok" {
        return Err(PyHornetError::Runtime(format!(
            "In-process executor error ({}): {}",
            resp.error_code.as_deref().unwrap_or("error"),
            resp.message
        )));
    }

    Ok(ExecutionResult {
        execution_id: exec_id,
        pid,
        timestamp: Utc::now().to_rfc3339(),
        ok: true,
        stdout: String::new(),
        stderr: String::new(),
        return_value: None,
        exception_type: None,
        exception_message: None,
        traceback: None,
        duration_ms: 0.0,
        payload_id,
        code_preview: preview,
    })
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn build_capture_wrapper(code: &str, result_path: &Path) -> Result<String> {
    let code_hex = hex_encode(code.as_bytes());
    let out_hex = hex_encode(result_path.to_string_lossy().as_bytes());
    Ok(format!(
        r#"def _pyhornet_native_exec():
    import sys

    class _Buf:
        def __init__(self):
            self._parts = []
            self.encoding = "utf-8"
        def write(self, s):
            if s:
                self._parts.append(str(s))
                return len(s)
            return 0
        def writelines(self, lines):
            for l in lines:
                self.write(l)
        def flush(self):
            pass
        def isatty(self):
            return False
        def getvalue(self):
            return "".join(self._parts)

    def _jstr(s):
        out = ['"']
        for ch in s:
            o = ord(ch)
            if ch == '"':
                out.append('\\"')
            elif ch == '\\':
                out.append('\\\\')
            elif o == 8:
                out.append('\\b')
            elif o == 12:
                out.append('\\f')
            elif o == 10:
                out.append('\\n')
            elif o == 13:
                out.append('\\r')
            elif o == 9:
                out.append('\\t')
            elif o < 32:
                out.append("\\u%04x" % o)
            elif o > 126:
                if o <= 0xFFFF:
                    out.append("\\u%04x" % o)
                else:
                    v = o - 0x10000
                    out.append("\\u%04x\\u%04x" % (0xD800 + (v >> 10), 0xDC00 + (v & 0x3FF)))
            else:
                out.append(ch)
        out.append('"')
        return "".join(out)

    def _jval(v):
        if v is None:
            return "null"
        if isinstance(v, bool):
            return "true" if v else "false"
        if isinstance(v, (int, float)):
            if v != v or v == float("inf") or v == float("-inf"):
                return "0"
            return repr(v)
        return _jstr(str(v))

    def _perf():
        try:
            import time as _time
            return _time.perf_counter()
        except Exception:
            return 0.0

    _out = bytes.fromhex("{out_hex}").decode("utf-8")
    _started = _perf()
    _stdout = _Buf()
    _stderr = _Buf()
    _ret = None
    _exc_type = None
    _exc_msg = None
    _tb = None
    _ok = True
    try:
        _code = bytes.fromhex("{code_hex}").decode("utf-8")
        _main = sys.modules.get("__main__")
        _ns = _main.__dict__ if _main is not None else globals()
        _old_out, _old_err = sys.stdout, sys.stderr
        sys.stdout, sys.stderr = _stdout, _stderr
        try:
            try:
                import ast as _ast
            except Exception:
                _ast = None
            if _ast is not None:
                _tree = _ast.parse(_code, filename="<pyhornet-inject>", mode="exec")
                _last_expr = None
                if _tree.body and isinstance(_tree.body[-1], _ast.Expr):
                    _expr_node = _tree.body.pop()
                    _last_expr = _ast.Expression(body=_expr_node.value)
                    _ast.fix_missing_locations(_last_expr)
                if _tree.body:
                    exec(compile(_tree, "<pyhornet-inject>", "exec"), _ns, _ns)
                if _last_expr is not None:
                    _val = eval(compile(_last_expr, "<pyhornet-inject>", "eval"), _ns, _ns)
                    if _val is not None:
                        _ret = repr(_val)
            else:
                try:
                    _compiled = compile(_code, "<pyhornet-inject>", "eval")
                    _val = eval(_compiled, _ns, _ns)
                    if _val is not None:
                        _ret = repr(_val)
                except SyntaxError:
                    exec(compile(_code, "<pyhornet-inject>", "exec"), _ns, _ns)
        finally:
            sys.stdout, sys.stderr = _old_out, _old_err
    except BaseException as _exc:
        if isinstance(_exc, KeyboardInterrupt):
            raise
        _ok = False
        _exc_type = type(_exc).__name__
        _exc_msg = str(_exc)
        try:
            import traceback as _traceback
            _tb = _traceback.format_exc()
        except Exception:
            _tb = _exc_type + ": " + _exc_msg
    _dur = round((_perf() - _started) * 1000.0, 3)
    try:
        import datetime as _datetime
        _ts = _datetime.datetime.now(_datetime.timezone.utc).isoformat()
    except Exception:
        _ts = ""
    _encoded = (
        "{{"
        + '"ok":' + _jval(_ok)
        + ',"stdout":' + _jval(_stdout.getvalue())
        + ',"stderr":' + _jval(_stderr.getvalue())
        + ',"return_value":' + _jval(_ret)
        + ',"exception_type":' + _jval(_exc_type)
        + ',"exception_message":' + _jval(_exc_msg)
        + ',"traceback":' + _jval(_tb)
        + ',"duration_ms":' + _jval(_dur)
        + ',"timestamp":' + _jval(_ts)
        + "}}"
    )
    try:
        import os as _os
        _tmp = _out + ".tmp"
        with open(_tmp, "w", encoding="ascii") as _fh:
            _fh.write(_encoded)
        _os.replace(_tmp, _out)
    except Exception:
        try:
            with open(_out, "w") as _fh:
                _fh.write(_encoded)
        except Exception:
            pass

try:
    _pyhornet_native_exec()
finally:
    try:
        del _pyhornet_native_exec
    except Exception:
        pass
"#
    ))
}

fn send_pipe_request(
    pid: u32,
    request: &PipeExecRequest,
    timeout: Duration,
) -> Result<PipeExecResponse> {
    let pipe_name = format!(r"\\.\pipe\executor_{pid}");
    let handle = connect_pipe_with_timeout(&pipe_name, timeout)?;

    let body = serde_json::to_vec(request)?;
    if body.is_empty() || body.len() > MAX_PIPE_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "pipe request size {} out of bounds",
            body.len()
        )));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);

    write_all(handle.as_raw(), &frame)?;
    unsafe {
        FlushFileBuffers(handle.as_raw());
    }

    let mut hdr = [0u8; 4];
    read_exact(handle.as_raw(), &mut hdr)?;
    let resp_len = u32::from_le_bytes(hdr) as usize;
    if resp_len == 0 || resp_len > MAX_PIPE_FRAME_BYTES {
        return Err(PyHornetError::Ipc(format!(
            "invalid pipe response frame size {resp_len}"
        )));
    }
    let mut resp_buf = vec![0u8; resp_len];
    read_exact(handle.as_raw(), &mut resp_buf)?;
    Ok(serde_json::from_slice(&resp_buf)?)
}

fn connect_pipe_with_timeout(pipe_name: &str, timeout: Duration) -> Result<OwnedHandle> {
    let wide = encode_wide_null(pipe_name);
    let deadline = Instant::now() + timeout;

    loop {
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if let Some(handle) = OwnedHandle::new(raw) {
            return Ok(handle);
        }
        let err = unsafe { GetLastError() };
        let now = Instant::now();
        if now >= deadline {
            return Err(PyHornetError::Ipc(format!(
                "timed out connecting to in-process executor pipe '{pipe_name}'"
            )));
        }
        let remaining = deadline.saturating_duration_since(now);
        match err {
            ERROR_PIPE_BUSY => {
                let wait_ms = remaining.as_millis().min(250).max(1) as u32;
                unsafe {
                    WaitNamedPipeW(wide.as_ptr(), wait_ms);
                }
            }
            ERROR_FILE_NOT_FOUND => {
                thread::sleep(remaining.min(Duration::from_millis(50)));
            }
            ERROR_ACCESS_DENIED => {
                return Err(PyHornetError::Ipc(format!(
                    "access denied connecting to '{pipe_name}' (Windows error {err})"
                )));
            }
            _ => {
                return Err(PyHornetError::Ipc(format!(
                    "failed to connect to '{pipe_name}' (Windows error {err})"
                )));
            }
        }
    }
}

fn write_all(handle: HANDLE, mut data: &[u8]) -> Result<()> {
    while !data.is_empty() {
        let len = data.len().min(u32::MAX as usize) as u32;
        let mut written: u32 = 0;
        let ok = unsafe { WriteFile(handle, data.as_ptr(), len, &mut written, ptr::null_mut()) };
        if ok == 0 || written == 0 {
            return Err(PyHornetError::Ipc(format!(
                "WriteFile failed on executor pipe (Windows error {})",
                unsafe { GetLastError() }
            )));
        }
        data = &data[written as usize..];
    }
    Ok(())
}

fn read_exact(handle: HANDLE, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        let len = buf.len().min(u32::MAX as usize) as u32;
        let mut read: u32 = 0;
        let ok = unsafe { ReadFile(handle, buf.as_mut_ptr(), len, &mut read, ptr::null_mut()) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_BROKEN_PIPE {
                return Err(PyHornetError::Ipc(
                    "executor pipe closed unexpectedly".to_string(),
                ));
            }
            return Err(PyHornetError::Ipc(format!(
                "ReadFile failed on executor pipe (Windows error {code})"
            )));
        }
        if read == 0 {
            return Err(PyHornetError::Ipc(
                "unexpected EOF on executor pipe".to_string(),
            ));
        }
        buf = &mut buf[read as usize..];
    }
    Ok(())
}
