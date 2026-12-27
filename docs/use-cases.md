# Use Cases

Simple recipes linked to the bundled sample app and diagnostic scripts.

## 1. Check What's Running Inside a Live Python Process

Inspect Python version, executable, `sys.path`, and platform using [`examples/scripts/runtime_info.py`](../examples/scripts/runtime_info.py):

```powershell
pyhornet scan
pyhornet inject run --pid <PID> --file .\examples\scripts\runtime_info.py
```

## 2. Dump Loaded Modules & Dependencies

See every module in `sys.modules` with [`examples/scripts/inspect_modules.py`](../examples/scripts/inspect_modules.py) or installed packages with [`examples/scripts/inspect_dependencies.py`](../examples/scripts/inspect_dependencies.py):

```powershell
pyhornet inject run --pid <PID> --file .\examples\scripts\inspect_modules.py
pyhornet inject run --pid <PID> --file .\examples\scripts\inspect_dependencies.py
```

## 3. Find Hung Threads or Stack Traces

Dump live thread stacks using [`examples/scripts/inspect_threads.py`](../examples/scripts/inspect_threads.py):

```powershell
pyhornet inject run --pid <PID> --file .\examples\scripts\inspect_threads.py
```

## 4. Inspect Environment Variables (Redacted)

Inspect environment keys using [`examples/scripts/inspect_env.py`](../examples/scripts/inspect_env.py) or generate a combined summary with [`examples/scripts/diagnostic_report.py`](../examples/scripts/diagnostic_report.py):

```powershell
pyhornet inject run --pid <PID> --file .\examples\scripts\inspect_env.py
pyhornet inject run --pid <PID> --file .\examples\scripts\diagnostic_report.py
```

## 5. Check Whether an `.exe` Contains Python (Without Running It)

```powershell
pyhornet detect C:\path\to\UnknownApp.exe
pyhornet debug inspect --file C:\path\to\UnknownApp.exe
```

Returns confidence (`Confirmed`, `Highly Likely`, `Possible`, `Not Detected`), packaging type (PyInstaller, cx_Freeze, Nuitka, embedded CPython), DLL references, and supported debug modes.

## 6. Debug a Python Script With Arguments & Breakpoints

Test with [`examples/sample_app/app.py`](../examples/sample_app/app.py):

```powershell
pyhornet debug launch .\examples\sample_app\app.py --stop-on-entry --bp 18 --args "--mode test"
```

## 7. Profile a Script and Save Timings

```powershell
pyhornet launch .\examples\sample_app\app.py --profile
pyhornet inject run --pid <PID> --file .\examples\scripts\performance_snapshot.py
```

## 8. Analyze a Python Project Directory

Check manifests, venvs, entry points, frameworks, and dependency issues on [`examples/sample_app/`](../examples/sample_app/):

```powershell
pyhornet inspect .\examples\sample_app
```
