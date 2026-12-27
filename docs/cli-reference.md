# CLI Reference

Source entry point: [`crates/pyhornet-cli/src/main.rs`](../crates/pyhornet-cli/src/main.rs).

Global flags available on every command:

- `--json` — emit machine-readable JSON
- `-q`, `--quiet` — suppress non-essential output
- `-v`, `--verbose` — verbose diagnostic logging

## Discovery & Analysis

```powershell
pyhornet scan                        # List running Python processes
pyhornet runtimes                    # List installed Python interpreters & venvs
pyhornet runtime info <PID>          # Loaded modules, threads, command line
pyhornet inspect <PROJECT_DIR>       # Dependencies, venvs, frameworks, issues
pyhornet detect <FILE>               # Static Python/bundle detection
pyhornet logs --limit 50             # Stored runtime event logs
pyhornet doctor                      # Windows, WebView2 & runtime diagnostics
```

## Launch & Profiling

```powershell
pyhornet launch <SCRIPT.py>
pyhornet launch <SCRIPT.py> --debug
pyhornet launch <SCRIPT.py> --profile
pyhornet launch <SCRIPT.py> --interpreter <PATH_TO_PYTHON> --level detailed
```

## Debugging (`debug`)

Source: [`crates/pyhornet-cli/src/debug.rs`](../crates/pyhornet-cli/src/debug.rs).

```powershell
pyhornet debug launch <TARGET> [--args "..."] [--cwd <DIR>] [--env KEY=VALUE] [--interpreter <EXE>] [--mode auto|dap|monitor] [--level basic|standard|detailed|deep] [--stop-on-entry] [--break-on-exceptions] [--external-console] [--bp <LINE>] [-- <TRAILING_ARGS>]
pyhornet debug processes
pyhornet debug inspect --pid <PID>
pyhornet debug inspect --file <PATH>
pyhornet debug status --pid <PID>
pyhornet debug attach --pid <PID>
pyhornet debug sessions
pyhornet debug detach --pid <PID>
```

## Runtime Injection (`inject`)

Source: [`crates/pyhornet-cli/src/inject.rs`](../crates/pyhornet-cli/src/inject.rs).

```powershell
pyhornet inject list
pyhornet inject inspect --pid <PID>
pyhornet inject attach --pid <PID>
pyhornet inject status [--pid <PID>]
pyhornet inject run --pid <PID> --code "<PYTHON>" [--timeout-ms 15000] [--yes]
pyhornet inject run --pid <PID> --file <SCRIPT.py> [--timeout-ms 15000] [--yes]
pyhornet inject payloads list
pyhornet inject payloads show <PAYLOAD_ID>
pyhornet inject payloads run <PAYLOAD_ID> --pid <PID> [--yes]
pyhornet inject console --pid <PID>
pyhornet inject history [--limit 30]
pyhornet inject detach --pid <PID>
```

## Workflows (`workflow`)

```powershell
pyhornet workflow list
pyhornet workflow run <ID_OR_NAME>
```
