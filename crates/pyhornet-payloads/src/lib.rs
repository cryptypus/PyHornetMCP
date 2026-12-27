use chrono::Utc;
use pyhornet_core::{PyHornetError, Result};
use pyhornet_storage::Storage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadCategory {
    RuntimeInspection,
    Diagnostics,
    Profiling,
    DeveloperUtilities,
    Custom,
}

impl PayloadCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            PayloadCategory::RuntimeInspection => "runtime_inspection",
            PayloadCategory::Diagnostics => "diagnostics",
            PayloadCategory::Profiling => "profiling",
            PayloadCategory::DeveloperUtilities => "developer_utilities",
            PayloadCategory::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: PayloadCategory,
    pub folder: String,
    pub tags: Vec<String>,
    pub code: String,
    pub permissions: Vec<String>,
    pub expected_output: String,
    pub compatibility: String,
    pub modifies_state: bool,
    pub builtin: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Detect common state-modifying or high-impact Python patterns so UI/CLI can prompt for confirmation.
pub fn code_may_modify_state(code: &str) -> bool {
    let patterns = [
        "sys.exit(",
        "os._exit(",
        "os.remove(",
        "os.unlink(",
        "shutil.rmtree(",
        "setattr(",
        "delattr(",
        "os.environ[",
        "subprocess.",
        "open(",
        "globals()[",
    ];
    patterns.iter().any(|p| code.contains(p))
}

/// Validate payload metadata and source before saving or executing.
pub fn validate_payload(payload: &PayloadDefinition) -> Result<()> {
    if payload.id.trim().is_empty() {
        return Err(PyHornetError::Runtime("payload id cannot be empty".to_string()));
    }
    if payload.name.trim().is_empty() {
        return Err(PyHornetError::Runtime("payload name cannot be empty".to_string()));
    }
    if payload.code.trim().is_empty() {
        return Err(PyHornetError::Runtime("payload Python source cannot be empty".to_string()));
    }
    if payload.code.contains('\0') {
        return Err(PyHornetError::Runtime(
            "payload source contains embedded NUL bytes".to_string(),
        ));
    }
    Ok(())
}

/// Return the curated library of premade read-only diagnostic & inspection payloads.
pub fn builtin_payloads() -> Vec<PayloadDefinition> {
    let ts = "2026-01-01T00:00:00Z".to_string();
    let mk = |id: &str,
              name: &str,
              desc: &str,
              cat: PayloadCategory,
              folder: &str,
              tags: &[&str],
              perms: &[&str],
              expected: &str,
              code: &str| PayloadDefinition {
        id: id.to_string(),
        name: name.to_string(),
        description: desc.to_string(),
        category: cat,
        folder: folder.to_string(),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        code: code.trim_start().to_string(),
        permissions: perms.iter().map(|s| s.to_string()).collect(),
        expected_output: expected.to_string(),
        compatibility: "Python 3.9+".to_string(),
        modifies_state: false,
        builtin: true,
        created_at: ts.clone(),
        updated_at: ts.clone(),
    };

    vec![
        // ---- Runtime Inspection ----
        mk(
            "runtime-info",
            "Inspect Python Version",
            "Prints Python version, executable path, architecture, PID, and prefix paths.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["version", "sys", "runtime"],
            &["read-runtime"],
            "JSON summary of Python version, executable, architecture, and working directory.",
            r#"
import json, os, platform, sys
print(json.dumps({
    "pid": os.getpid(),
    "python_version": platform.python_version(),
    "implementation": platform.python_implementation(),
    "executable": sys.executable,
    "architecture": platform.architecture()[0],
    "prefix": sys.prefix,
    "cwd": os.getcwd(),
}, indent=2))
"#,
        ),
        mk(
            "loaded-modules",
            "List Loaded Modules",
            "Enumerates currently loaded modules in sys.modules with source file paths.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["modules", "sys.modules"],
            &["read-runtime"],
            "Sorted list of module names and their backing file paths.",
            r#"
import sys
names = sorted(sys.modules.keys())
print(f"Loaded modules ({len(names)}):")
for name in names:
    mod = sys.modules.get(name)
    print(f"  {name:<36} {getattr(mod, '__file__', None) or '<builtin>'}")
"#,
        ),
        mk(
            "imported-packages",
            "Inspect Imported Packages",
            "Lists installed distributions via importlib.metadata alongside loaded status.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["packages", "metadata"],
            &["read-runtime"],
            "Installed package names, versions, and whether currently imported.",
            r#"
import importlib.metadata as md, sys
loaded = set(sys.modules.keys())
items = []
for dist in md.distributions():
    name = dist.metadata.get("Name")
    if name:
        norm = name.lower().replace("-", "_")
        items.append((name, dist.version, norm in loaded))
for name, ver, is_loaded in sorted(items, key=lambda x: x[0].lower()):
    mark = "loaded" if is_loaded else "installed"
    print(f"  {name:<30} {ver:<14} [{mark}]")
"#,
        ),
        mk(
            "active-threads",
            "List Active Threads",
            "Lists all live Python threads with IDs, names, daemon flags, and top frames.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["threads", "concurrency"],
            &["read-runtime"],
            "Thread list with ident, name, daemon status, and current frame location.",
            r#"
import sys, threading
frames = sys._current_frames()
for t in threading.enumerate():
    fr = frames.get(t.ident)
    loc = f"{fr.f_code.co_filename}:{fr.f_lineno} ({fr.f_code.co_name})" if fr else "<no frame>"
    print(f"Thread {t.ident:<8} name={t.name!r:<22} daemon={str(t.daemon):<5} @ {loc}")
"#,
        ),
        mk(
            "environment-info",
            "Inspect Environment Info",
            "Displays process environment variables with secret/credential values redacted by default.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["env", "redacted"],
            &["read-env"],
            "Sorted key=value list with sensitive keys masked as [REDACTED].",
            r#"
import os
SENSITIVE = ("secret", "password", "passwd", "token", "api_key", "apikey", "private_key", "auth", "credential", "cookie")
for k in sorted(os.environ):
    v = "[REDACTED]" if any(tok in k.lower() for tok in SENSITIVE) else os.environ[k]
    print(f"{k}={v}")
"#,
        ),
        mk(
            "app-modules",
            "Inspect Application Modules",
            "Filters sys.modules to show user application modules outside stdlib and site-packages.",
            PayloadCategory::RuntimeInspection,
            "runtime-inspection",
            &["app", "modules"],
            &["read-runtime"],
            "Application-specific loaded modules and file paths.",
            r#"
import os, sys
cwd = os.path.abspath(os.getcwd()).lower()
found = []
for name, mod in sorted(sys.modules.items()):
    path = getattr(mod, "__file__", None)
    if not path:
        continue
    low = os.path.abspath(path).lower()
    if "site-packages" not in low and (low.startswith(cwd) or name == "__main__"):
        found.append((name, path))
print(f"Application modules ({len(found)}):")
for name, path in found:
    print(f"  {name:<30} {path}")
"#,
        ),
        // ---- Diagnostics ----
        mk(
            "runtime-diagnostics",
            "Collect Runtime Diagnostics",
            "Collects a structured JSON health snapshot covering GC, threads, modules, and recursion limit.",
            PayloadCategory::Diagnostics,
            "diagnostics",
            &["health", "diagnostics"],
            &["read-runtime"],
            "JSON report of runtime health counters.",
            r#"
import gc, json, os, platform, sys, threading
print(json.dumps({
    "pid": os.getpid(),
    "python": platform.python_version(),
    "threads": threading.active_count(),
    "loaded_modules": len(sys.modules),
    "gc_enabled": gc.isenabled(),
    "gc_counts": list(gc.get_count()),
    "recursion_limit": sys.getrecursionlimit(),
}, indent=2))
"#,
        ),
        mk(
            "exception-info",
            "Inspect Last Exception",
            "Checks sys.last_type / sys.last_value / sys.exc_info for recent exception details.",
            PayloadCategory::Diagnostics,
            "diagnostics",
            &["exceptions", "traceback"],
            &["read-runtime"],
            "Last recorded exception type, message, and formatted traceback if present.",
            r#"
import sys, traceback
exc_type = getattr(sys, "last_type", None)
exc_val = getattr(sys, "last_value", None)
exc_tb = getattr(sys, "last_traceback", None)
if exc_type is None:
    print("No unhandled sys.last_type exception recorded in interpreter.")
else:
    print("".join(traceback.format_exception(exc_type, exc_val, exc_tb)))
"#,
        ),
        mk(
            "check-module",
            "Check Module Availability",
            "Checks whether a target module name is installed and resolvable via importlib.util.find_spec.",
            PayloadCategory::Diagnostics,
            "diagnostics",
            &["importlib", "availability"],
            &["read-runtime"],
            "Module spec availability and origin path.",
            r#"
import importlib.util
TARGET_MODULE = "json"
spec = importlib.util.find_spec(TARGET_MODULE)
if spec is None:
    print(f"Module '{TARGET_MODULE}' is NOT available.")
else:
    print(f"Module '{TARGET_MODULE}' found: origin={spec.origin}")
"#,
        ),
        mk(
            "gc-stats",
            "Inspect Garbage Collector Stats",
            "Reports GC generation counts, thresholds, tracked object total, and uncollectable garbage.",
            PayloadCategory::Diagnostics,
            "diagnostics",
            &["gc", "memory"],
            &["read-runtime"],
            "JSON summary of garbage collector counters and thresholds.",
            r#"
import gc, json
print(json.dumps({
    "enabled": gc.isenabled(),
    "counts": list(gc.get_count()),
    "thresholds": list(gc.get_threshold()),
    "tracked_objects": len(gc.get_objects()),
    "uncollectable_garbage": len(gc.garbage),
    "stats": gc.get_stats(),
}, indent=2))
"#,
        ),
        mk(
            "memory-stats",
            "Report Memory Statistics",
            "Reports tracemalloc status, current/peak traced bytes, and sys.getallocatedblocks().",
            PayloadCategory::Diagnostics,
            "diagnostics",
            &["memory", "tracemalloc"],
            &["read-runtime"],
            "JSON memory block and tracemalloc statistics.",
            r#"
import json, sys, tracemalloc
tracing = tracemalloc.is_tracing()
cur, peak = tracemalloc.get_traced_memory() if tracing else (0, 0)
print(json.dumps({
    "allocated_blocks": sys.getallocatedblocks(),
    "tracemalloc_active": tracing,
    "traced_current_bytes": cur,
    "traced_peak_bytes": peak,
}, indent=2))
"#,
        ),
        // ---- Profiling ----
        mk(
            "execution-timing",
            "Collect Execution Timing",
            "Captures high-resolution process/perf clock counters and active trace/profile hook status.",
            PayloadCategory::Profiling,
            "profiling",
            &["timing", "perf"],
            &["read-runtime"],
            "JSON process CPU time, perf counter, and active hook indicators.",
            r#"
import json, sys, time
print(json.dumps({
    "perf_counter_s": round(time.perf_counter(), 6),
    "process_time_s": round(time.process_time(), 6),
    "thread_time_s": round(time.thread_time(), 6),
    "has_trace_hook": sys.gettrace() is not None,
    "has_profile_hook": sys.getprofile() is not None,
}, indent=2))
"#,
        ),
        mk(
            "thread-activity",
            "Inspect Thread Activity & Stacks",
            "Captures full Python stack traces for every active thread in the process.",
            PayloadCategory::Profiling,
            "profiling",
            &["threads", "stacks"],
            &["read-runtime"],
            "Formatted stack traces grouped by thread ID and name.",
            r#"
import sys, threading, traceback
frames = sys._current_frames()
threads = {t.ident: t for t in threading.enumerate()}
for ident, frame in frames.items():
    t = threads.get(ident)
    print(f"=== Thread {ident} ({t.name if t else 'unregistered'}) ===")
    print("".join(traceback.format_stack(frame)).rstrip())
"#,
        ),
        mk(
            "profiler-stats",
            "Capture Quick cProfile Snapshot",
            "Runs a short non-destructive micro-probe under cProfile to verify profiler overhead & stats.",
            PayloadCategory::Profiling,
            "profiling",
            &["cProfile", "profiling"],
            &["read-runtime"],
            "Top functions reported by cProfile summary.",
            r#"
import cProfile, io, pstats
pr = cProfile.Profile()
pr.enable()
_ = sum(i * i for i in range(10000))
pr.disable()
buf = io.StringIO()
pstats.Stats(pr, stream=buf).sort_stats("tottime").print_stats(10)
print(buf.getvalue())
"#,
        ),
        // ---- Developer Utilities ----
        mk(
            "object-info",
            "Inspect __main__ Object Info",
            "Lists user-defined globals in __main__ with their type, memory size, and preview value.",
            PayloadCategory::DeveloperUtilities,
            "developer-utilities",
            &["objects", "main"],
            &["read-runtime"],
            "Table of non-dunder __main__ globals with types and sizes.",
            r#"
import sys
main_mod = sys.modules.get("__main__")
items = [(k, v) for k, v in vars(main_mod).items() if not k.startswith("__")] if main_mod else []
print(f"__main__ globals ({len(items)}):")
for k, v in sorted(items):
    print(f"  {k:<24} {type(v).__name__:<16} {sys.getsizeof(v):>6} B  {repr(v)[:80]}")
"#,
        ),
        mk(
            "object-types",
            "Inspect Top Object Types",
            "Counts the 20 most frequent Python object types currently tracked by the garbage collector.",
            PayloadCategory::DeveloperUtilities,
            "developer-utilities",
            &["types", "gc", "memory"],
            &["read-runtime"],
            "Top 20 object types sorted by instance count.",
            r#"
import collections, gc
counts = collections.Counter(type(o).__name__ for o in gc.get_objects())
for typ, count in counts.most_common(20):
    print(f"  {typ:<28} {count:>8}")
"#,
        ),
        mk(
            "module-attributes",
            "Inspect Selected Module Attributes",
            "Lists public attributes and callables exported by a selected loaded module.",
            PayloadCategory::DeveloperUtilities,
            "developer-utilities",
            &["module", "attributes"],
            &["read-runtime"],
            "Sorted public attributes and their types for TARGET_MODULE.",
            r#"
import sys
TARGET_MODULE = "sys"
mod = sys.modules.get(TARGET_MODULE)
if mod is None:
    print(f"Module '{TARGET_MODULE}' is not loaded.")
else:
    attrs = [a for a in dir(mod) if not a.startswith("_")]
    print(f"{TARGET_MODULE} public attributes ({len(attrs)}):")
    for a in attrs[:50]:
        val = getattr(mod, a, None)
        print(f"  {a:<28} {type(val).__name__}")
"#,
        ),
        mk(
            "custom-diagnostic",
            "Custom Diagnostic Template",
            "Starter template for authoring custom read-only runtime diagnostic scripts.",
            PayloadCategory::DeveloperUtilities,
            "developer-utilities",
            &["template", "custom"],
            &["read-runtime"],
            "Custom output printed to stdout.",
            r#"
import os, sys
print(f"Attached to PID {os.getpid()} running Python {sys.version.split()[0]}")
"#,
        ),
    ]
}

/// Shared repository combining built-in payloads and SQLite-persisted custom payloads.
pub struct PayloadStore<'a> {
    storage: &'a Storage,
}

impl<'a> PayloadStore<'a> {
    pub fn new(storage: &'a Storage) -> Self {
        Self { storage }
    }

    pub fn list_all(&self) -> Result<Vec<PayloadDefinition>> {
        let mut out = builtin_payloads();
        for raw in self.storage.list_custom_payloads_json()? {
            if let Ok(p) = serde_json::from_str::<PayloadDefinition>(&raw) {
                out.push(p);
            }
        }
        Ok(out)
    }

    pub fn get(&self, id_or_name: &str) -> Result<Option<PayloadDefinition>> {
        let all = self.list_all()?;
        Ok(all
            .into_iter()
            .find(|p| p.id.eq_ignore_ascii_case(id_or_name) || p.name.eq_ignore_ascii_case(id_or_name)))
    }

    pub fn save_custom(&self, mut payload: PayloadDefinition) -> Result<PayloadDefinition> {
        let now = Utc::now().to_rfc3339();
        if payload.id.trim().is_empty() {
            payload.id = format!("custom-{}", uuid::Uuid::new_v4());
        }
        if payload.created_at.is_empty() {
            payload.created_at = now.clone();
        }
        payload.updated_at = now;
        payload.builtin = false;
        payload.modifies_state = payload.modifies_state || code_may_modify_state(&payload.code);
        validate_payload(&payload)?;

        let json = serde_json::to_string(&payload)?;
        self.storage.save_custom_payload_json(
            &payload.id,
            &payload.name,
            payload.category.as_str(),
            &payload.folder,
            &payload.created_at,
            &payload.updated_at,
            &json,
        )?;
        Ok(payload)
    }

    pub fn delete_custom(&self, id: &str) -> Result<bool> {
        if builtin_payloads().iter().any(|p| p.id == id) {
            return Err(PyHornetError::Runtime(
                "cannot delete a built-in payload; duplicate it as a custom payload instead".to_string(),
            ));
        }
        self.storage.delete_custom_payload(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_all_premade_categories() {
        let all = builtin_payloads();
        assert!(all.len() >= 18);
        assert!(all.iter().any(|p| p.id == "runtime-info"));
        assert!(all.iter().any(|p| p.category == PayloadCategory::RuntimeInspection));
        assert!(all.iter().any(|p| p.category == PayloadCategory::Diagnostics));
        assert!(all.iter().any(|p| p.category == PayloadCategory::Profiling));
        assert!(all.iter().any(|p| p.category == PayloadCategory::DeveloperUtilities));
    }

    #[test]
    fn persists_and_deletes_custom_payloads() {
        let storage = Storage::open_in_memory().unwrap();
        let store = PayloadStore::new(&storage);

        let saved = store
            .save_custom(PayloadDefinition {
                id: "my-diag".to_string(),
                name: "My Diag".to_string(),
                description: "Custom check".to_string(),
                category: PayloadCategory::Custom,
                folder: "team".to_string(),
                tags: vec!["custom".to_string()],
                code: "print('ok')".to_string(),
                permissions: vec!["read-runtime".to_string()],
                expected_output: "ok".to_string(),
                compatibility: "Python 3.9+".to_string(),
                modifies_state: false,
                builtin: false,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .unwrap();
        assert!(!saved.builtin);
        assert!(store.get("my-diag").unwrap().is_some());
        assert!(store.delete_custom("my-diag").unwrap());
        assert!(store.get("my-diag").unwrap().is_none());
    }

    #[test]
    fn detects_potentially_state_modifying_code() {
        assert!(code_may_modify_state("import os; os.remove('tmp.txt')"));
        assert!(!code_may_modify_state("import sys; print(sys.version)"));
    }
}
