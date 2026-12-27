# Runtime Injection

Execute Python code and diagnostic payloads inside a running Windows Python process (standard `python.exe`, PyInstaller bundles, or embedded runtimes).

## How It Works

PyHornet uses two transport paths in [`crates/pyhornet-injector/src/lib.rs`](../crates/pyhornet-injector/src/lib.rs):

1. **Native `executor.dll` bridge** ([`native_bridge.rs`](../crates/pyhornet-injector/src/native_bridge.rs))
   - Works on accessible Python processes without requiring `pyhornet_agent` to be imported ahead of time.
   - Validates matching architecture (`x64` ↔ `x64` / `x86` ↔ `x86`) and loads `executor.dll` into the target process.
   - Sends framed requests over `\\.\pipe\executor_<PID>` and captures `stdout`, `stderr`, return values, exceptions, and tracebacks.
   - Uses a zero-dependency wrapper (imports only built-in `sys`, with pure-Python stream buffering and ASCII JSON encoding) so it works even inside stripped/frozen runtimes where modules like `json`, `io`, `ast`, or `traceback` are missing.
2. **Optional `pyhornet_agent` TCP bridge** ([`attach_server.py`](../python-agent/pyhornet_agent/attach_server.py))
   - Used automatically when a process starts with `python -m pyhornet_agent.runner <script.py> --attachable` or calls `pyhornet_agent.enable_attachment()`.
   - Listens on `127.0.0.1` only.

No extra launch flag is required; OS access controls (`OpenProcess` permissions and integrity levels) still apply.

## CLI Workflow

```powershell
# 1. Discover running Python processes
pyhornet inject list

# 2. Inspect a PID before attaching
pyhornet inject inspect --pid 4820

# 3. Attach
pyhornet inject attach --pid 4820

# 4. Run inline Python or a script file
pyhornet inject run --pid 4820 --code "import sys; print(sys.version)"
pyhornet inject run --pid 4820 --file .\examples\scripts\runtime_info.py

# 5. Run a built-in diagnostic payload
pyhornet inject payloads list
pyhornet inject payloads run runtime-info --pid 4820

# 6. Open an interactive REPL attached to the PID
pyhornet inject console --pid 4820

# 7. Detach without stopping the target process
pyhornet inject detach --pid 4820
```

State-modifying code requires `--yes` on the CLI (and confirmation in Studio).

## Source Files

- Attachment & execution service: [`crates/pyhornet-injector/src/lib.rs`](../crates/pyhornet-injector/src/lib.rs)
- Native `executor.dll` pipe bridge: [`crates/pyhornet-injector/src/native_bridge.rs`](../crates/pyhornet-injector/src/native_bridge.rs)
- Payload library & state-change detector: [`crates/pyhornet-payloads/src/lib.rs`](../crates/pyhornet-payloads/src/lib.rs)
- CLI commands: [`crates/pyhornet-cli/src/inject.rs`](../crates/pyhornet-cli/src/inject.rs)
- Studio view: [`studio/src/pages/InjectionPage.tsx`](../studio/src/pages/InjectionPage.tsx)
- Opt-in Python agent server: [`python-agent/pyhornet_agent/attach_server.py`](../python-agent/pyhornet_agent/attach_server.py)
- End-to-end test: [`crates/pyhornet-cli/tests/integration_tests.rs`](../crates/pyhornet-cli/tests/integration_tests.rs)
