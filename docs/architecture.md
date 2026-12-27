# Architecture

Both `pyhornet.exe` (CLI) and `pyhornet-studio.exe` (desktop app) share the same Rust crates under `crates/`.

| Crate | Responsibility |
| --- | --- |
| [`pyhornet-core`](../crates/pyhornet-core/src/lib.rs) | Shared models, error types, secret redaction, command-line parsing ([`auth.rs`](../crates/pyhornet-core/src/auth.rs)) |
| [`pyhornet-storage`](../crates/pyhornet-storage/src/lib.rs) | Bundled WAL-mode SQLite database, migrations, saved targets, payloads, history |
| [`pyhornet-process`](../crates/pyhornet-process/src/lib.rs) | Windows PSAPI / ToolHelp32 process, module, thread, architecture, and command-line inspection |
| [`pyhornet-runtime`](../crates/pyhornet-runtime/src/lib.rs) | Python interpreter discovery (`py`, `PATH`, common dirs, venvs) and script runner |
| [`pyhornet-scanner`](../crates/pyhornet-scanner/src/lib.rs) | Static detector for `.py`, `.pyc`, `.pyd`, `.whl`, `.zip`, `.pyz`, PE binaries, PyInstaller, cx_Freeze, Nuitka |
| [`pyhornet-projects`](../crates/pyhornet-projects/src/lib.rs) | Project manifest parser, framework detection, import graph, and issue checks |
| [`pyhornet-ipc`](../crates/pyhornet-ipc/src/lib.rs) | Framed local TCP IPC protocol |
| [`pyhornet-debugger`](../crates/pyhornet-debugger/src/lib.rs) | Non-blocking DAP client, `OutputRing`, and unified [`DebugService`](../crates/pyhornet-debugger/src/manager.rs) |
| [`pyhornet-injector`](../crates/pyhornet-injector/src/lib.rs) | Runtime attachment, `pyhornet_agent` TCP client, and [`executor.dll` bridge](../crates/pyhornet-injector/src/native_bridge.rs) |
| [`pyhornet-payloads`](../crates/pyhornet-payloads/src/lib.rs) | 18 built-in diagnostic payloads + SQLite custom payload store |
| [`pyhornet-profiler`](../crates/pyhornet-profiler/src/lib.rs) | Function/module/thread profiler and A/B diffing |
| [`pyhornet-workflows`](../crates/pyhornet-workflows/src/lib.rs) | On-demand DAG workflow validator and executor |
| [`pyhornet-installer`](../crates/pyhornet-installer/src/lib.rs) | Install/uninstall engine, `PATH`, shortcuts, and Windows registry integration |
| [`pyhornet-cli`](../crates/pyhornet-cli/src/main.rs) | Standalone `pyhornet.exe` CLI + integration tests |
| [`pyhornet-setup`](../crates/pyhornet-setup/src/main.rs) | Self-contained `PyHornet-Setup.exe` Windows installer ([`build.rs`](../crates/pyhornet-setup/build.rs) embeds CLI, Studio, `executor.dll`, `python-agent/`, `docs/`, and `examples/`) |

## Companion Components

- [`python-agent/`](../python-agent/pyhornet_agent/) — zero-dependency stdlib Python agent (`dap_server.py`, `attach_server.py`, `runner.py`, `profiler.py`, `events.py`)
- [`studio/`](../studio/) — Tauri 2 desktop frontend (`src/pages/`, `src-tauri/src/main.rs`)
- `executor.dll` — native in-process CPython runner built from the sibling `executor` crate, staged alongside `pyhornet.exe` and `pyhornet-studio.exe`
