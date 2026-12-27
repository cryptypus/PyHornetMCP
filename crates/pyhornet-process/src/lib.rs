use std::collections::{BTreeMap, HashSet};
use std::ffi::{c_void, CString};
use std::mem::{size_of, transmute, zeroed};
use std::path::Path;
use std::ptr;

use pyhornet_core::auth::{
    command_line_authorization, parse_windows_command_line, DebugAuthorizationStatus,
};
use pyhornet_core::process::{
    Architecture, DebugAvailability, ModuleInfo, ProcessDetail, ProcessInfo, ThreadInfo,
};
use pyhornet_core::{PyHornetError, Result};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::debug;
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GetLastError, BOOL, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER,
    FALSE, HANDLE, HMODULE, INVALID_HANDLE_VALUE, MAX_PATH, TRUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::ProcessStatus::{
    EnumProcessModulesEx, EnumProcesses, GetModuleBaseNameW, GetModuleFileNameExW,
    GetProcessMemoryInfo, LIST_MODULES_ALL, PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
    IMAGE_FILE_MACHINE_UNKNOWN,
};
#[cfg(target_arch = "x86")]
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, IsWow64Process, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

const STILL_ACTIVE: u32 = 259;
const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

/// RAII Win32 handle wrapper.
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
        // SAFETY: Exclusively owns a valid handle from `OpenProcess` or `CreateToolhelp32Snapshot`.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Returns `true` if `module_name` matches case-insensitive `python<digits>.dll`.
pub fn is_python_runtime_dll(module_name: &str) -> bool {
    let lower = module_name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("python") else {
        return false;
    };
    let Some(digits) = rest.strip_suffix(".dll") else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Prioritize full versioned runtime DLLs (e.g. `python311.dll`) over `python3.dll`.
pub fn select_best_python_module<'a>(modules: &'a [ModuleInfo]) -> Option<&'a ModuleInfo> {
    let mut best: Option<(&'a ModuleInfo, bool, usize, u64)> = None;
    for m in modules {
        if !is_python_runtime_dll(&m.name) {
            continue;
        }
        let lower = m.name.to_ascii_lowercase();
        let digits = &lower["python".len()..lower.len() - ".dll".len()];
        let is_versioned = digits.len() >= 2;
        let numeric = digits.parse::<u64>().unwrap_or(0);
        let replace = match best {
            None => true,
            Some((_, b_ver, b_len, b_num)) => {
                (is_versioned, digits.len(), numeric) > (b_ver, b_len, b_num)
            }
        };
        if replace {
            best = Some((m, is_versioned, digits.len(), numeric));
        }
    }
    best.map(|(m, _, _, _)| m)
}

/// Convert a runtime DLL name such as `python311.dll` into a display version like `3.11`.
pub fn format_python_version_from_dll(dll_name: &str) -> String {
    let lower = dll_name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("python") else {
        return "unknown".to_string();
    };
    let Some(digits) = rest.strip_suffix(".dll") else {
        return "unknown".to_string();
    };
    if digits.len() >= 2 {
        format!("{}.{}", &digits[..1], &digits[1..])
    } else if !digits.is_empty() {
        format!("{digits}.x")
    } else {
        "unknown".to_string()
    }
}

/// Classify a Python process's runtime host type for display in CLI and Studio.
pub fn classify_runtime_type(
    _base_name: &str,
    py_dll_path: &str,
    is_embedded: bool,
    is_managed: bool,
) -> String {
    if is_managed {
        return "PyHornet Managed".to_string();
    }
    let lower_dll = py_dll_path.to_ascii_lowercase();
    if lower_dll.contains("\\_mei") || lower_dll.contains("\\_internal\\") {
        return "Packaged Python (PyInstaller)".to_string();
    }
    if is_embedded {
        "Embedded Python Runtime".to_string()
    } else {
        "Standard Python".to_string()
    }
}

/// Check whether a Windows PID is currently alive (`STILL_ACTIVE`).
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let Some(handle) = OwnedHandle::new(raw) else {
        return false;
    };
    let mut exit_code: u32 = 0;
    let ok = unsafe { GetExitCodeProcess(handle.as_raw(), &mut exit_code) };
    ok != 0 && exit_code == STILL_ACTIVE
}

/// Read the actual OS command line of a running Windows process via
/// `NtQueryInformationProcess(ProcessCommandLineInformation)`.
///
/// Returns `Err` if the process does not exist or OS permissions restrict access.
pub fn read_process_command_line(pid: u32) -> Result<String> {
    if pid == 0 {
        return Err(PyHornetError::ProcessNotFound(0));
    }
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let handle = OwnedHandle::new(raw).ok_or_else(|| {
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
    query_command_line_from_handle(handle.as_raw()).ok_or_else(|| {
        PyHornetError::AccessDenied {
            pid,
            code: ERROR_ACCESS_DENIED,
        }
    })
}

/// Evaluate `--debuggable` authorization directly for any running PID.
/// Returns `(authorization_status, Option<command_line>, parsed_args)`.
pub fn inspect_process_authorization(
    pid: u32,
) -> (DebugAuthorizationStatus, Option<String>, Vec<String>) {
    match read_process_command_line(pid) {
        Ok(cmdline) => {
            let auth = command_line_authorization(Some(&cmdline));
            let args = parse_windows_command_line(&cmdline);
            (auth, Some(cmdline), args)
        }
        Err(_) => (DebugAuthorizationStatus::Inaccessible, None, Vec::new()),
    }
}

type NtQueryInformationProcessFn = unsafe extern "system" fn(
    HANDLE,
    u32,
    *mut c_void,
    u32,
    *mut u32,
) -> i32;

type IsWow64Process2Fn = unsafe extern "system" fn(HANDLE, *mut u16, *mut u16) -> BOOL;

static NT_QUERY_INFO_PROCESS: OnceLock<Option<NtQueryInformationProcessFn>> = OnceLock::new();
static IS_WOW64_PROCESS_2: OnceLock<Option<IsWow64Process2Fn>> = OnceLock::new();

#[derive(Clone)]
struct ProcessScanCache {
    captured_at: Instant,
    managed_pids: HashSet<u32>,
    processes: Vec<ProcessInfo>,
}

static PROCESS_SCAN_CACHE: OnceLock<Mutex<Option<ProcessScanCache>>> = OnceLock::new();

fn process_scan_cache() -> &'static Mutex<Option<ProcessScanCache>> {
    PROCESS_SCAN_CACHE.get_or_init(|| Mutex::new(None))
}

/// Clear the cached process scan results so the next scan queries Windows directly.
pub fn invalidate_process_cache() {
    if let Ok(mut guard) = process_scan_cache().lock() {
        *guard = None;
    }
}

/// Discover running Python processes, reusing a recent scan if it is within `max_age`
/// and the managed PID set matches. Never caches authorization changes across different
/// managed sets.
pub fn scan_python_processes_cached(
    managed_pids: &HashSet<u32>,
    max_age: Duration,
) -> Result<Vec<ProcessInfo>> {
    if let Ok(guard) = process_scan_cache().lock()
        && let Some(entry) = guard.as_ref()
        && entry.captured_at.elapsed() <= max_age
        && entry.managed_pids == *managed_pids
    {
        return Ok(entry.processes.clone());
    }
    let fresh = scan_python_processes(managed_pids)?;
    if let Ok(mut guard) = process_scan_cache().lock() {
        *guard = Some(ProcessScanCache {
            captured_at: Instant::now(),
            managed_pids: managed_pids.clone(),
            processes: fresh.clone(),
        });
    }
    Ok(fresh)
}

fn current_filetime_100ns() -> u64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    (dur.as_nanos() / 100) as u64 + 116_444_736_000_000_000
}

fn nt_query_information_process() -> Option<NtQueryInformationProcessFn> {
    *NT_QUERY_INFO_PROCESS.get_or_init(|| {
        let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(ntdll.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let name = CString::new("NtQueryInformationProcess").ok()?;
        let sym = unsafe { GetProcAddress(module, name.as_ptr().cast()) }?;
        Some(unsafe { transmute::<_, NtQueryInformationProcessFn>(sym) })
    })
}

fn is_wow64_process_2() -> Option<IsWow64Process2Fn> {
    *IS_WOW64_PROCESS_2.get_or_init(|| {
        let k32: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(k32.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let name = CString::new("IsWow64Process2").ok()?;
        let sym = unsafe { GetProcAddress(module, name.as_ptr().cast()) }?;
        Some(unsafe { transmute::<_, IsWow64Process2Fn>(sym) })
    })
}

/// Discover all accessible running Windows processes hosting a Python runtime DLL.
/// Scans PIDs concurrently across a bounded worker pool to keep full-system scans fast.
pub fn scan_python_processes(managed_pids: &HashSet<u32>) -> Result<Vec<ProcessInfo>> {
    let pids: Vec<u32> = enumerate_pids()?.into_iter().filter(|&p| p != 0).collect();
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    let now_100ns = current_filetime_100ns();
    let workers = pids
        .len()
        .min(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4))
        .clamp(1, 6);

    let mut out = if workers <= 1 || pids.len() < 16 {
        let mut items = Vec::new();
        for pid in pids {
            match inspect_process(pid, managed_pids.contains(&pid), now_100ns) {
                Ok(Some(info)) => items.push(info),
                Ok(None) => {}
                Err(err) => debug!("Skipping PID {pid}: {err}"),
            }
        }
        items
    } else {
        let chunk_size = pids.len().div_ceil(workers);
        std::thread::scope(|scope| {
            let handles: Vec<_> = pids
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        for &pid in chunk {
                            match inspect_process(pid, managed_pids.contains(&pid), now_100ns) {
                                Ok(Some(info)) => local.push(info),
                                Ok(None) => {}
                                Err(err) => debug!("Skipping PID {pid}: {err}"),
                            }
                        }
                        local
                    })
                })
                .collect();
            let mut combined = Vec::new();
            for handle in handles {
                if let Ok(local) = handle.join() {
                    combined.extend(local);
                }
            }
            combined
        })
    };

    // Sort debuggable processes first, then by PID.
    out.sort_by(|a, b| b.is_debuggable.cmp(&a.is_debuggable).then(a.pid.cmp(&b.pid)));
    Ok(out)
}

/// Inspect a single PID and return full process detail (modules, threads, command line, warnings).
pub fn get_process_detail(pid: u32, is_managed: bool) -> Result<ProcessDetail> {
    if pid == 0 {
        return Err(PyHornetError::ProcessNotFound(0));
    }
    let handle = open_process_query(pid)?;
    let modules = enumerate_modules(handle.as_raw(), pid)?;
    let py_mod = select_best_python_module(&modules);

    let base_name = query_module_base_name(handle.as_raw(), ptr::null_mut())
        .unwrap_or_else(|| "<unknown>".to_string());
    let executable_path = query_module_full_path(handle.as_raw(), ptr::null_mut())
        .unwrap_or_else(|| base_name.clone());
    let arch = query_architecture_from_handle(handle.as_raw());
    let memory_bytes = query_memory_bytes(handle.as_raw());
    let cpu_percent = query_cpu_usage_estimate(handle.as_raw(), current_filetime_100ns());
    let command_line = query_command_line_from_handle(handle.as_raw());
    let command_line_args = command_line
        .as_deref()
        .map(parse_windows_command_line)
        .unwrap_or_default();
    let authorization = if command_line.is_some() {
        DebugAuthorizationStatus::Debuggable
    } else {
        command_line_authorization(None)
    };
    let (python_dll, python_version, runtime_path, is_embedded, runtime_type, attachment_compatible) =
        match py_mod {
            Some(m) => {
                let embedded = !is_standard_python_exe(&base_name);
                let rt_dir = Path::new(&m.path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| m.path.clone());
                let rt_type = classify_runtime_type(&base_name, &m.path, embedded, is_managed);
                (
                    m.name.clone(),
                    format_python_version_from_dll(&m.name),
                    rt_dir,
                    embedded,
                    rt_type,
                    true,
                )
            }
            None => (
                String::new(),
                "none".to_string(),
                String::new(),
                false,
                "Non-Python Process".to_string(),
                false,
            ),
        };
    // Any accessible process hosting a Python runtime DLL is debuggable without extra CLI flags.
    let is_debuggable = attachment_compatible;

    let debug_status = if is_managed {
        DebugAvailability::ManagedReady
    } else if !attachment_compatible {
        DebugAvailability::AccessRestricted
    } else if is_embedded {
        DebugAvailability::EmbeddedOrUninitialized
    } else {
        DebugAvailability::ManagedReady
    };

    let threads = enumerate_threads_for_pid(pid).unwrap_or_default();
    let mut warnings = Vec::new();
    let environment = BTreeMap::new();
    if command_line.is_none() {
        warnings.push(
            "Process command line could not be read due to OS restrictions."
                .to_string(),
        );
    }
    if !attachment_compatible {
        warnings.push("No Python runtime DLL (python3xx.dll) detected in this process.".to_string());
    }
    if is_embedded {
        warnings.push(
            "Python runtime DLL is hosted inside a packaged or embedded executable.".to_string(),
        );
    }

    Ok(ProcessDetail {
        process: ProcessInfo {
            pid,
            base_name,
            python_dll,
            python_version,
            architecture: arch,
            executable_path,
            runtime_path,
            runtime_type,
            command_line,
            command_line_args,
            authorization,
            authorization_detail: authorization.detail().to_string(),
            attachment_compatible,
            is_debuggable,
            debug_status,
            memory_bytes,
            cpu_percent,
            is_embedded,
            is_managed,
        },
        modules,
        threads,
        environment,
        access_warnings: warnings,
    })
}

fn inspect_process(pid: u32, is_managed: bool, now_100ns: u64) -> Result<Option<ProcessInfo>> {
    let handle = open_process_query(pid)?;
    // Fast two-phase detection: scan module base names into a stack buffer first, avoiding
    // full-path syscalls and heap allocations for all non-Python Windows processes.
    let Some(py_mod) = find_best_python_module_fast(handle.as_raw(), pid)? else {
        return Ok(None);
    };

    let base_name = query_module_base_name(handle.as_raw(), ptr::null_mut())
        .unwrap_or_else(|| "<unknown>".to_string());
    let executable_path = query_module_full_path(handle.as_raw(), ptr::null_mut())
        .unwrap_or_else(|| base_name.clone());
    let runtime_path = Path::new(&py_mod.path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| py_mod.path.clone());
    let is_embedded = !is_standard_python_exe(&base_name);
    let runtime_type = classify_runtime_type(&base_name, &py_mod.path, is_embedded, is_managed);

    let command_line = query_command_line_from_handle(handle.as_raw());
    let command_line_args = command_line
        .as_deref()
        .map(parse_windows_command_line)
        .unwrap_or_default();
    let authorization = if command_line.is_some() {
        DebugAuthorizationStatus::Debuggable
    } else {
        command_line_authorization(None)
    };
    let is_debuggable = true;

    let debug_status = if is_managed {
        DebugAvailability::ManagedReady
    } else if is_embedded {
        DebugAvailability::EmbeddedOrUninitialized
    } else {
        DebugAvailability::ManagedReady
    };

    Ok(Some(ProcessInfo {
        pid,
        base_name,
        python_dll: py_mod.name.clone(),
        python_version: format_python_version_from_dll(&py_mod.name),
        architecture: query_architecture_from_handle(handle.as_raw()),
        executable_path,
        runtime_path,
        runtime_type,
        command_line,
        command_line_args,
        authorization,
        authorization_detail: authorization.detail().to_string(),
        attachment_compatible: true,
        is_debuggable,
        debug_status,
        memory_bytes: query_memory_bytes(handle.as_raw()),
        cpu_percent: query_cpu_usage_estimate(handle.as_raw(), now_100ns),
        is_embedded,
        is_managed,
    }))
}

fn query_command_line_from_handle(handle: HANDLE) -> Option<String> {
    let func = nt_query_information_process()?;

    let mut buf_size = 4096usize;
    for _ in 0..3 {
        // Align buffer for `UnicodeString` pointer reads.
        let mut buf: Vec<u64> = vec![0u64; buf_size.div_ceil(8)];
        let byte_cap = (buf.len() * 8) as u32;
        let mut return_len: u32 = 0;

        let status = unsafe {
            func(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr().cast(),
                byte_cap,
                &mut return_len,
            )
        };

        if status == STATUS_INFO_LENGTH_MISMATCH
            || status == STATUS_BUFFER_TOO_SMALL
            || status == STATUS_BUFFER_OVERFLOW
        {
            if return_len == 0 || return_len > 2 * 1024 * 1024 {
                return None;
            }
            buf_size = (return_len as usize) + 64;
            continue;
        }

        if status < 0 {
            return None;
        }

        let us = unsafe { &*(buf.as_ptr() as *const UnicodeString) };
        if us.length == 0 {
            return Some(String::new());
        }
        if us.buffer.is_null() {
            return None;
        }
        let u16_len = (us.length / 2) as usize;
        // Validate that `us.buffer` resides within our allocated buffer.
        let base_addr = buf.as_ptr() as usize;
        let end_addr = base_addr + (buf.len() * 8);
        let str_addr = us.buffer as usize;
        let str_end = str_addr.checked_add(u16_len * 2)?;
        if str_addr < base_addr || str_end > end_addr {
            return None;
        }
        let slice = unsafe { std::slice::from_raw_parts(us.buffer, u16_len) };
        return Some(String::from_utf16_lossy(slice));
    }
    None
}

fn is_standard_python_exe(base_name: &str) -> bool {
    let lower = base_name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "python.exe" | "pythonw.exe" | "python3.exe" | "py.exe"
    ) || (lower.starts_with("python3") && lower.ends_with(".exe"))
}

fn enumerate_pids() -> Result<Vec<u32>> {
    let mut cap = 1024usize;
    loop {
        let mut buf = vec![0u32; cap];
        let mut needed: u32 = 0;
        let ok = unsafe {
            EnumProcesses(
                buf.as_mut_ptr(),
                (buf.len() * size_of::<u32>()) as u32,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(PyHornetError::WindowsApi {
                api: "EnumProcesses",
                code: unsafe { GetLastError() },
            });
        }
        let count = (needed as usize) / size_of::<u32>();
        if count < buf.len() || cap >= 65_536 {
            buf.truncate(count);
            return Ok(buf);
        }
        cap = (cap * 2).min(65_536);
    }
}

fn open_process_query(pid: u32) -> Result<OwnedHandle> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
    OwnedHandle::new(raw).ok_or_else(|| {
        let code = unsafe { GetLastError() };
        match code {
            ERROR_INVALID_PARAMETER => PyHornetError::ProcessNotFound(pid),
            ERROR_ACCESS_DENIED => PyHornetError::AccessDenied { pid, code },
            _ => PyHornetError::WindowsApi {
                api: "OpenProcess",
                code,
            },
        }
    })
}

fn enumerate_raw_modules(handle: HANDLE, pid: u32) -> Result<Vec<HMODULE>> {
    let mut cap = 256usize;
    loop {
        let mut buf: Vec<HMODULE> = vec![ptr::null_mut(); cap];
        let mut needed: u32 = 0;
        let ok = unsafe {
            EnumProcessModulesEx(
                handle,
                buf.as_mut_ptr(),
                (buf.len() * size_of::<HMODULE>()) as u32,
                &mut needed,
                LIST_MODULES_ALL,
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            return if code == ERROR_ACCESS_DENIED {
                Err(PyHornetError::AccessDenied { pid, code })
            } else {
                Err(PyHornetError::WindowsApi {
                    api: "EnumProcessModulesEx",
                    code,
                })
            };
        }
        let count = (needed as usize) / size_of::<HMODULE>();
        if count <= buf.len() || cap >= 16_384 {
            buf.truncate(count.min(buf.len()));
            return Ok(buf);
        }
        cap = count.min(16_384);
    }
}

/// Fast Python runtime DLL matcher operating directly on UTF-16 base names without heap allocation.
fn parse_python_dll_score_u16(units: &[u16]) -> Option<(bool, usize, u64)> {
    // Shortest valid name is "python3.dll" (11 chars).
    if units.len() < 11 {
        return None;
    }
    const PREFIX: &[u8] = b"python";
    const SUFFIX: &[u8] = b".dll";
    for (i, &expected) in PREFIX.iter().enumerate() {
        let u = units[i];
        if u > 0x7f || (u as u8).to_ascii_lowercase() != expected {
            return None;
        }
    }
    let suffix_start = units.len() - SUFFIX.len();
    for (i, &expected) in SUFFIX.iter().enumerate() {
        let u = units[suffix_start + i];
        if u > 0x7f || (u as u8).to_ascii_lowercase() != expected {
            return None;
        }
    }
    let digits = &units[PREFIX.len()..suffix_start];
    if digits.is_empty() {
        return None;
    }
    let mut numeric: u64 = 0;
    for &u in digits {
        if !(b'0' as u16..=b'9' as u16).contains(&u) {
            return None;
        }
        numeric = numeric.saturating_mul(10).saturating_add((u - b'0' as u16) as u64);
    }
    Some((digits.len() >= 2, digits.len(), numeric))
}

fn find_best_python_module_fast(handle: HANDLE, pid: u32) -> Result<Option<ModuleInfo>> {
    let raw_mods = enumerate_raw_modules(handle, pid)?;
    let mut buf = [0u16; MAX_PATH as usize];
    let mut best: Option<(HMODULE, (bool, usize, u64))> = None;

    for m in raw_mods {
        let len = unsafe { GetModuleBaseNameW(handle, m, buf.as_mut_ptr(), buf.len() as u32) };
        if len == 0 {
            continue;
        }
        if let Some(score) = parse_python_dll_score_u16(&buf[..len as usize]) {
            let replace = match best {
                None => true,
                Some((_, b_score)) => score > b_score,
            };
            if replace {
                best = Some((m, score));
            }
        }
    }

    let Some((best_mod, _)) = best else {
        return Ok(None);
    };
    let name = query_module_base_name(handle, best_mod).unwrap_or_default();
    let path = query_module_full_path(handle, best_mod).unwrap_or_else(|| name.clone());
    Ok(Some(ModuleInfo { name, path }))
}

fn enumerate_modules(handle: HANDLE, pid: u32) -> Result<Vec<ModuleInfo>> {
    let raw_mods = enumerate_raw_modules(handle, pid)?;
    let mut out = Vec::with_capacity(raw_mods.len());
    for m in raw_mods {
        if let Some(name) = query_module_base_name(handle, m) {
            let path = query_module_full_path(handle, m).unwrap_or_else(|| name.clone());
            out.push(ModuleInfo { name, path });
        }
    }
    Ok(out)
}

fn query_module_base_name(handle: HANDLE, module: HMODULE) -> Option<String> {
    let mut buf = [0u16; MAX_PATH as usize];
    let len = unsafe { GetModuleBaseNameW(handle, module, buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn query_module_full_path(handle: HANDLE, module: HMODULE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameExW(handle, module, buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn query_memory_bytes(handle: HANDLE) -> u64 {
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { zeroed() };
    counters.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let ok = unsafe { GetProcessMemoryInfo(handle, &mut counters, counters.cb) };
    if ok != 0 {
        counters.WorkingSetSize as u64
    } else {
        0
    }
}

fn query_cpu_usage_estimate(handle: HANDLE, now_100ns: u64) -> f32 {
    let mut creation: FILETIME = unsafe { zeroed() };
    let mut exit: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    let ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return 0.0;
    }
    let total_cpu_100ns = filetime_to_u64(kernel) + filetime_to_u64(user);
    let start_100ns = filetime_to_u64(creation);
    if now_100ns > start_100ns {
        let elapsed = (now_100ns - start_100ns) as f64;
        ((total_cpu_100ns as f64 / elapsed) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn query_process_architecture(pid: u32) -> Result<Architecture> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let handle = OwnedHandle::new(raw).ok_or_else(|| {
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
    Ok(query_architecture_from_handle(handle.as_raw()))
}

fn query_architecture_from_handle(handle: HANDLE) -> Architecture {
    if let Some(arch) = try_is_wow64_process2(handle) {
        return arch;
    }
    let mut is_wow64: BOOL = FALSE;
    if unsafe { IsWow64Process(handle, &mut is_wow64) } != 0 {
        if is_wow64 == TRUE {
            return Architecture::X86;
        }
        #[cfg(target_arch = "x86_64")]
        return Architecture::X64;
        #[cfg(target_arch = "aarch64")]
        return Architecture::Arm64;
        #[cfg(target_arch = "x86")]
        {
            let mut self_wow64: BOOL = FALSE;
            if unsafe { IsWow64Process(GetCurrentProcess(), &mut self_wow64) } != 0
                && self_wow64 == TRUE
            {
                return Architecture::X64;
            }
            return Architecture::X86;
        }
    }
    Architecture::Unknown
}

fn try_is_wow64_process2(handle: HANDLE) -> Option<Architecture> {
    let func = is_wow64_process_2()?;

    let mut proc_machine: u16 = 0;
    let mut native_machine: u16 = 0;
    if unsafe { func(handle, &mut proc_machine, &mut native_machine) } == 0 {
        return None;
    }
    let machine = if proc_machine != IMAGE_FILE_MACHINE_UNKNOWN {
        proc_machine
    } else {
        native_machine
    };
    Some(match machine {
        IMAGE_FILE_MACHINE_AMD64 => Architecture::X64,
        IMAGE_FILE_MACHINE_I386 => Architecture::X86,
        IMAGE_FILE_MACHINE_ARM64 => Architecture::Arm64,
        _ => Architecture::Unknown,
    })
}

fn enumerate_threads_for_pid(pid: u32) -> Result<Vec<ThreadInfo>> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    let snapshot = OwnedHandle::new(raw).ok_or_else(|| PyHornetError::WindowsApi {
        api: "CreateToolhelp32Snapshot",
        code: unsafe { GetLastError() },
    })?;

    let mut entry: THREADENTRY32 = unsafe { zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;

    let mut out = Vec::new();
    if unsafe { Thread32First(snapshot.as_raw(), &mut entry) } != 0 {
        loop {
            if entry.th32OwnerProcessID == pid {
                out.push(ThreadInfo {
                    thread_id: entry.th32ThreadID,
                    base_priority: entry.tpBasePri,
                });
            }
            if unsafe { Thread32Next(snapshot.as_raw(), &mut entry) } == 0 {
                break;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_python_dll_patterns_and_versions() {
        assert!(is_python_runtime_dll("python311.dll"));
        assert!(is_python_runtime_dll("PYTHON312.DLL"));
        assert!(!is_python_runtime_dll("python.dll"));
        assert!(!is_python_runtime_dll("pythoncom311.dll"));
        assert_eq!(format_python_version_from_dll("python311.dll"), "3.11");
        assert_eq!(format_python_version_from_dll("python3.dll"), "3.x");
    }

    #[test]
    fn prioritizes_versioned_dll_over_forwarder() {
        let mods = vec![
            ModuleInfo {
                name: "python3.dll".to_string(),
                path: r"C:\Python311\python3.dll".to_string(),
            },
            ModuleInfo {
                name: "python311.dll".to_string(),
                path: r"C:\Python311\python311.dll".to_string(),
            },
        ];
        assert_eq!(
            select_best_python_module(&mods).unwrap().name,
            "python311.dll"
        );
    }

    #[test]
    fn queries_current_process_architecture_and_command_line() {
        let pid = std::process::id();
        let arch = query_process_architecture(pid).unwrap();
        assert_ne!(arch, Architecture::Unknown);
        assert!(is_process_alive(pid));

        let cmd = read_process_command_line(pid).expect("should read current process command line");
        assert!(!cmd.is_empty());
    }
}
