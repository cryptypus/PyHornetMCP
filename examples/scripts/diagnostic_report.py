"""Diagnostic script: generate a combined JSON diagnostic report."""
import gc, json, os, platform, sys, threading

print(json.dumps({
    "pid": os.getpid(),
    "python": platform.python_version(),
    "executable": sys.executable,
    "platform": platform.platform(),
    "cwd": os.getcwd(),
    "modules_loaded": len(sys.modules),
    "active_threads": threading.active_count(),
    "gc_counts": list(gc.get_count()),
}, indent=2))
