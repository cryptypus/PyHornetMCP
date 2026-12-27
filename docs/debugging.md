# Debugging

PyHornet uses one shared Rust debugging backend ([`crates/pyhornet-debugger/`](../crates/pyhornet-debugger/)) for both `pyhornet.exe` and `pyhornet-studio.exe`.

## Supported Targets

Static classification is handled by [`inspect_debug_target`](../crates/pyhornet-scanner/src/lib.rs) before launching:

| Target Type | Detection | Mode |
| --- | --- | --- |
| Python script (`.py`, `.pyw`) | Extension + syntax/imports | Full DAP (breakpoints, stepping, stack, locals/globals, `setVariable`, REPL, stdout/stderr) |
| Python executable (`python.exe`, `py.exe`) | Name + PE metadata | Full DAP (when a `.py` arg is passed) or Launch & Monitor |
| PyInstaller bundle (`.exe`) | CArchive cookie / `_internal` + `base_library.zip` | Launch & Monitor + live runtime inspection |
| Other packaged Python (`.exe`, `.pyz`) | `cx_Freeze` / Nuitka / ZipApp markers | Launch & Monitor + live runtime inspection |
| Embedded CPython `.exe` | Versioned `python3xx.dll` + C API markers | Launch & Monitor + live runtime inspection |
| Unsupported native `.exe` | No Python runtime markers | Rejected clearly (never assumed to contain Python) |

## Launching & Controlling Sessions

```powershell
# Launch a script with arguments and working directory preserved
pyhornet debug launch .\examples\sample_app\app.py --args "--config prod.json" --cwd .\examples\sample_app

# Pause on entry or set breakpoints
pyhornet debug launch .\examples\sample_app\app.py --stop-on-entry --bp 18

# Run in a separate Windows console window
pyhornet debug launch .\examples\sample_app\app.py --external-console

# Inspect a file or running PID
pyhornet debug inspect --file .\dist\MyApp.exe
pyhornet debug inspect --pid 4820
```

## Attaching to a Running Process

```powershell
pyhornet debug processes
pyhornet debug status --pid 4820
pyhornet debug attach --pid 4820
pyhornet debug sessions
pyhornet debug detach --pid 4820
```

Detaching leaves the target process running. If the target exits during an active session, the session transitions cleanly to `terminated`.

## Source Files

- Non-blocking DAP client & `OutputRing`: [`crates/pyhornet-debugger/src/lib.rs`](../crates/pyhornet-debugger/src/lib.rs)
- Unified launch/attach session manager: [`crates/pyhornet-debugger/src/manager.rs`](../crates/pyhornet-debugger/src/manager.rs)
- Target classification & PE scanner: [`crates/pyhornet-scanner/src/lib.rs`](../crates/pyhornet-scanner/src/lib.rs)
- Pure-stdlib DAP server (`bdb`): [`python-agent/pyhornet_agent/dap_server.py`](../python-agent/pyhornet_agent/dap_server.py)
- Runner & argument forwarding: [`python-agent/pyhornet_agent/runner.py`](../python-agent/pyhornet_agent/runner.py)
- CLI commands: [`crates/pyhornet-cli/src/debug.rs`](../crates/pyhornet-cli/src/debug.rs)
- Studio Debugger page: [`studio/src/pages/DebuggerPage.tsx`](../studio/src/pages/DebuggerPage.tsx)
- Studio Console component: [`studio/src/components/debug/DebugConsole.tsx`](../studio/src/components/debug/DebugConsole.tsx)
