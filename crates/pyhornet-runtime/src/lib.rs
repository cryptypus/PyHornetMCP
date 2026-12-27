use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pyhornet_core::config::app_data_dir;
use pyhornet_core::process::Architecture;
use pyhornet_core::runtime::PythonRuntimeInfo;
use pyhornet_core::script::ScriptExecutionResult;
use pyhornet_core::{hidden_command, PyHornetError, Result};
use serde::{Deserialize, Serialize};
use tracing::debug;

const PROBE_SNIPPET: &str = r#"import importlib.util, json, os, platform, site, sys
site_pkgs = None
try:
    pkgs = site.getsitepackages()
    site_pkgs = pkgs[0] if pkgs else None
except Exception:
    pass
print(json.dumps({
    "executable": sys.executable,
    "version": platform.python_version(),
    "arch": platform.architecture()[0],
    "machine": platform.machine(),
    "is_venv": (getattr(sys, "base_prefix", sys.prefix) != sys.prefix),
    "is_embedded": any(f.endswith("._pth") for f in os.listdir(os.path.dirname(sys.executable))),
    "site_packages": site_pkgs,
    "has_debugpy": importlib.util.find_spec("debugpy") is not None,
    "has_pip": importlib.util.find_spec("pip") is not None,
}))"#;

#[derive(Debug, Deserialize)]
struct ProbeOutput {
    executable: String,
    version: String,
    arch: String,
    machine: String,
    is_venv: bool,
    is_embedded: bool,
    site_packages: Option<String>,
    has_debugpy: bool,
    has_pip: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRuntimeEntry {
    file_size: u64,
    mtime_secs: u64,
    info: PythonRuntimeInfo,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DiskRuntimeCache {
    version: u32,
    entries: BTreeMap<String, CachedRuntimeEntry>,
    #[serde(default)]
    last_scan_secs: u64,
    #[serde(default)]
    last_candidates: Vec<(String, String)>,
}

const RUNTIME_CACHE_VERSION: u32 = 1;
const CANDIDATE_LIST_TTL_SECS: u64 = 30;

static MEM_RUNTIME_CACHE: OnceLock<Mutex<Option<(Instant, Vec<PathBuf>, Vec<PythonRuntimeInfo>)>>> =
    OnceLock::new();

fn mem_runtime_cache() -> &'static Mutex<Option<(Instant, Vec<PathBuf>, Vec<PythonRuntimeInfo>)>> {
    MEM_RUNTIME_CACHE.get_or_init(|| Mutex::new(None))
}

fn runtime_cache_path() -> PathBuf {
    app_data_dir().join("cache").join("runtimes.json")
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

fn file_signature(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((meta.len(), mtime_secs))
}

fn load_disk_cache() -> DiskRuntimeCache {
    let path = runtime_cache_path();
    let Ok(raw) = fs::read_to_string(path) else {
        return DiskRuntimeCache {
            version: RUNTIME_CACHE_VERSION,
            ..Default::default()
        };
    };
    match serde_json::from_str::<DiskRuntimeCache>(&raw) {
        Ok(c) if c.version == RUNTIME_CACHE_VERSION => c,
        _ => DiskRuntimeCache {
            version: RUNTIME_CACHE_VERSION,
            ..Default::default()
        },
    }
}

fn save_disk_cache(cache: &DiskRuntimeCache) {
    let path = runtime_cache_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(cache) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

/// Clear both in-memory and disk runtime discovery caches.
pub fn invalidate_runtime_cache() {
    if let Ok(mut guard) = mem_runtime_cache().lock() {
        *guard = None;
    }
    let _ = fs::remove_file(runtime_cache_path());
}

/// Discover installed Python interpreters on Windows without mutating system PATH or Python.
/// Reuses an in-memory + mtime-validated disk cache so repeat CLI and Studio invocations avoid
/// respawning `py -0p`, `where.exe`, and `python.exe -I -c ...` probes for unchanged runtimes.
pub fn discover_runtimes(extra_search_roots: &[PathBuf]) -> Vec<PythonRuntimeInfo> {
    if let Ok(guard) = mem_runtime_cache().lock()
        && let Some((captured, roots, list)) = guard.as_ref()
        && captured.elapsed() <= Duration::from_secs(CANDIDATE_LIST_TTL_SECS)
        && roots.as_slice() == extra_search_roots
    {
        return list.clone();
    }

    let mut disk_cache = load_disk_cache();
    let now_secs = unix_secs_now();

    // Reuse cached candidate paths briefly for the default search roots so CLI `doctor` / `runtimes`
    // avoid spawning `py -0p` and `where.exe` on every call while still validating file signatures.
    let candidates: Vec<(PathBuf, String)> = if extra_search_roots.is_empty()
        && !disk_cache.last_candidates.is_empty()
        && now_secs.saturating_sub(disk_cache.last_scan_secs) <= CANDIDATE_LIST_TTL_SECS
        && disk_cache
            .last_candidates
            .iter()
            .all(|(p, _)| Path::new(p).is_file())
    {
        disk_cache
            .last_candidates
            .iter()
            .map(|(p, s)| (PathBuf::from(p), s.clone()))
            .collect()
    } else {
        let fresh = collect_candidates(extra_search_roots);
        if extra_search_roots.is_empty() {
            disk_cache.last_scan_secs = now_secs;
            disk_cache.last_candidates = fresh
                .iter()
                .map(|(p, s)| (p.to_string_lossy().into_owned(), s.clone()))
                .collect();
        }
        fresh
    };

    let result = resolve_candidates_with_cache(candidates, &mut disk_cache);
    save_disk_cache(&disk_cache);

    if let Ok(mut guard) = mem_runtime_cache().lock() {
        *guard = Some((Instant::now(), extra_search_roots.to_vec(), result.clone()));
    }
    result
}

/// Force a full uncached runtime scan (re-spawning `py -0p`, `where.exe`, and probes).
pub fn discover_runtimes_uncached(extra_search_roots: &[PathBuf]) -> Vec<PythonRuntimeInfo> {
    let candidates = collect_candidates(extra_search_roots);
    let mut disk_cache = DiskRuntimeCache {
        version: RUNTIME_CACHE_VERSION,
        last_scan_secs: unix_secs_now(),
        last_candidates: if extra_search_roots.is_empty() {
            candidates
                .iter()
                .map(|(p, s)| (p.to_string_lossy().into_owned(), s.clone()))
                .collect()
        } else {
            Vec::new()
        },
        entries: BTreeMap::new(),
    };
    let result = resolve_candidates_with_cache(candidates, &mut disk_cache);
    if extra_search_roots.is_empty() {
        save_disk_cache(&disk_cache);
    }
    if let Ok(mut guard) = mem_runtime_cache().lock() {
        *guard = Some((Instant::now(), extra_search_roots.to_vec(), result.clone()));
    }
    result
}

fn collect_candidates(extra_search_roots: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();

    // 1. Windows Python Launcher (`py -0p`)
    if let Ok(output) = hidden_command("py").args(["-0p"]).output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            if let Some(path) = extract_path_from_py_launcher_line(line) {
                candidates.push((path, "py-launcher".to_string()));
            }
        }
    }

    // 2. PATH search via `where.exe python`
    if let Ok(output) = hidden_command("where.exe").arg("python").output()
        && output.status.success()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.to_ascii_lowercase().contains("windowsapps") {
                candidates.push((PathBuf::from(trimmed), "PATH".to_string()));
            }
        }
    }

    // 3. Standard per-user and system install folders
    let mut roots = Vec::new();
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(local_app_data).join("Programs").join("Python"));
    }
    roots.push(PathBuf::from(r"C:\Program Files"));
    roots.push(PathBuf::from(r"C:\"));
    roots.extend(extra_search_roots.iter().cloned());

    for root in roots {
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.starts_with("python") || name == ".venv" || name == "venv" {
                    let direct = entry.path().join("python.exe");
                    if direct.is_file() {
                        candidates.push((direct, "filesystem".to_string()));
                    }
                    let scripts = entry.path().join("Scripts").join("python.exe");
                    if scripts.is_file() {
                        candidates.push((scripts, "venv".to_string()));
                    }
                }
            }
        }
    }

    candidates
}

fn resolve_candidates_with_cache(
    candidates: Vec<(PathBuf, String)>,
    disk_cache: &mut DiskRuntimeCache,
) -> Vec<PythonRuntimeInfo> {
    // Deduplicate by normalized lowercase path and serve valid hits from cache.
    let mut seen = HashSet::new();
    let mut discovered = Vec::new();
    let mut to_probe: Vec<(String, PathBuf, String, Option<(u64, u64)>)> = Vec::new();

    for (path, source) in candidates {
        if !path.is_file() {
            continue;
        }
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let key = canonical.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let sig = file_signature(&canonical);
        if let Some((size, mtime)) = sig
            && let Some(cached) = disk_cache.entries.get(&key)
            && cached.file_size == size
            && cached.mtime_secs == mtime
        {
            let mut info = cached.info.clone();
            info.discovery_source = source;
            discovered.push(info);
            continue;
        }
        to_probe.push((key, canonical, source, sig));
    }

    // Probe uncached interpreters in parallel when more than one needs probing.
    if to_probe.len() == 1 {
        let (key, canonical, source, sig) = to_probe.remove(0);
        match probe_interpreter(&canonical, &source) {
            Ok(info) => {
                if let Some((size, mtime)) = sig {
                    disk_cache.entries.insert(
                        key,
                        CachedRuntimeEntry {
                            file_size: size,
                            mtime_secs: mtime,
                            info: info.clone(),
                        },
                    );
                }
                discovered.push(info);
            }
            Err(err) => debug!("Skipping interpreter '{}': {err}", canonical.display()),
        }
    } else if !to_probe.is_empty() {
        let probed: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = to_probe
                .into_iter()
                .map(|(key, canonical, source, sig)| {
                    scope.spawn(move || {
                        let res = probe_interpreter(&canonical, &source);
                        (key, canonical, sig, res)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        for (key, canonical, sig, res) in probed {
            match res {
                Ok(info) => {
                    if let Some((size, mtime)) = sig {
                        disk_cache.entries.insert(
                            key,
                            CachedRuntimeEntry {
                                file_size: size,
                                mtime_secs: mtime,
                                info: info.clone(),
                            },
                        );
                    }
                    discovered.push(info);
                }
                Err(err) => debug!("Skipping interpreter '{}': {err}", canonical.display()),
            }
        }
    }

    discovered.sort_by(|a, b| b.version.cmp(&a.version).then(a.executable_path.cmp(&b.executable_path)));
    discovered
}

/// Inspect a specific Python executable and return structured runtime metadata.
pub fn probe_interpreter(executable: &Path, discovery_source: &str) -> Result<PythonRuntimeInfo> {
    if !executable.is_file() {
        return Err(PyHornetError::NotFound(executable.to_path_buf()));
    }
    let output = hidden_command(executable)
        .args(["-I", "-c", PROBE_SNIPPET])
        .output()
        .map_err(|e| {
            PyHornetError::Runtime(format!(
                "failed to launch '{}': {e}",
                executable.display()
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PyHornetError::Runtime(format!(
            "interpreter probe failed for '{}': {}",
            executable.display(),
            stderr.trim()
        )));
    }

    let probe: ProbeOutput = serde_json::from_slice(&output.stdout).map_err(|e| {
        PyHornetError::Runtime(format!(
            "invalid probe output from '{}': {e}",
            executable.display()
        ))
    })?;

    let architecture = parse_probe_architecture(&probe.arch, &probe.machine);
    let clean_path = strip_verbatim_prefix(&probe.executable);

    Ok(PythonRuntimeInfo {
        id: format!("rt-{}", simple_hash(&clean_path)),
        executable_path: clean_path,
        version: probe.version,
        architecture,
        is_embedded: probe.is_embedded,
        is_venv: probe.is_venv,
        site_packages: probe.site_packages,
        has_debugpy: probe.has_debugpy,
        has_pip: probe.has_pip,
        discovery_source: discovery_source.to_string(),
    })
}

/// Create an isolated virtual environment at `venv_dir` using `interpreter`.
pub fn create_virtual_env(interpreter: &Path, venv_dir: &Path) -> Result<PathBuf> {
    if !interpreter.is_file() {
        return Err(PyHornetError::NotFound(interpreter.to_path_buf()));
    }
    let output = hidden_command(interpreter)
        .args(["-m", "venv"])
        .arg(venv_dir)
        .output()?;
    if !output.status.success() {
        return Err(PyHornetError::Runtime(format!(
            "venv creation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let venv_python = venv_dir.join("Scripts").join("python.exe");
    Ok(venv_python)
}

/// Execute Python script source inside a managed Python interpreter and capture stdout/stderr.
pub fn execute_script_source(
    interpreter: &Path,
    script_id: Option<String>,
    source: &str,
    working_dir: Option<&Path>,
    env_vars: &BTreeMap<String, String>,
) -> Result<ScriptExecutionResult> {
    if !interpreter.is_file() {
        return Err(PyHornetError::NotFound(interpreter.to_path_buf()));
    }
    let temp_script = std::env::temp_dir().join(format!(
        "pyhornet_script_{}.py",
        uuid::Uuid::new_v4()
    ));
    fs::write(&temp_script, source)?;

    let started = Instant::now();
    let mut cmd = hidden_command(interpreter);
    cmd.arg("-u").arg(&temp_script);
    if let Some(dir) = working_dir {
        cmd.current_dir(dir);
    }
    for (k, v) in env_vars {
        cmd.env(k, v);
    }
    let output = cmd.output();
    let _ = fs::remove_file(&temp_script);

    let output = output?;
    Ok(ScriptExecutionResult {
        script_id,
        interpreter_path: interpreter.to_string_lossy().into_owned(),
        exit_code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

fn extract_path_from_py_launcher_line(line: &str) -> Option<PathBuf> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Format: `-V:3.11 *        C:\Program Files\Python311\python.exe`
    let lower = trimmed.to_ascii_lowercase();
    let exe_idx = lower.rfind(".exe")?;
    let end = exe_idx + 4;
    let slice = &trimmed[..end];
    let drive_idx = slice.find(":\\")?;
    if drive_idx == 0 {
        return None;
    }
    Some(PathBuf::from(&slice[drive_idx - 1..]))
}

fn parse_probe_architecture(arch: &str, machine: &str) -> Architecture {
    let m = machine.to_ascii_lowercase();
    if m.contains("arm64") || m.contains("aarch64") {
        Architecture::Arm64
    } else if arch.starts_with("64") {
        Architecture::X64
    } else if arch.starts_with("32") {
        Architecture::X86
    } else {
        Architecture::Unknown
    }
}

fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

fn simple_hash(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_py_launcher_output_line() {
        let line = r" -V:3.11 *        C:\Program Files\Python311\python.exe";
        assert_eq!(
            extract_path_from_py_launcher_line(line),
            Some(PathBuf::from(r"C:\Program Files\Python311\python.exe"))
        );
    }

    #[test]
    fn discovers_local_python_runtime() {
        let runtimes = discover_runtimes(&[]);
        assert!(!runtimes.is_empty(), "expected at least one local Python runtime");
    }
}
