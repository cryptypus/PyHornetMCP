"""Diagnostic script: inspect runtime version, executable, architecture, and paths."""
import json, os, platform, sys

print(json.dumps({
    "pid": os.getpid(),
    "executable": sys.executable,
    "python_version": platform.python_version(),
    "architecture": platform.architecture()[0],
    "cwd": os.getcwd(),
    "sys_path_count": len(sys.path),
}, indent=2))
