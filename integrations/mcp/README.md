# PyHornet MCP Server

Exposes all non-interactive [PyHornet CLI](https://github.com/cryptypus/PyHornet/releases) commands plus live runtime inspection, memory scan/patch, and dynamic analysis tools (45 tools total) over MCP stdio, returning structured JSON objects to local MCP clients.

List-valued CLI outputs are wrapped as `{"items": [...], "count": N}`. The interactive `pyhornet inject console` REPL is intentionally omitted.

## Prerequisites

- [PyHornet CLI](https://github.com/cryptypus/PyHornet/releases) (`pyhornet.exe`)
- [uv](https://docs.astral.sh/uv/) (Python 3.10+)

## Client Configuration

Substitute the absolute paths for your `PyHornetMCP` checkout, `pyhornet.exe`, and target project directory:

```json
{
  "mcpServers": {
    "pyhornet": {
      "command": "uv",
      "args": [
        "run", "--script", "C:/path/to/PyHornetMCP/integrations/mcp/server.py",
        "--cli", "C:/Tools/PyHornet/pyhornet.exe",
        "--project", "C:/src/my-app"
      ]
    }
  }
}
```

On first launch, `uv` installs `mcp==2.3.0` in an isolated environment.

## Tools

- **Project & static analysis:** `inspect_project`, `detect_file`
- **Discovery & diagnostics:** `scan_processes`, `list_runtimes`, `runtime_info`, `get_logs`, `doctor`
- **Execution & workflows:** `launch_script`, `workflow_list`, `workflow_run`
- **Debugging:** `debug_processes`, `debug_inspect`, `debug_status`, `debug_attach`, `debug_sessions`, `debug_detach`, `debug_launch`
- **Runtime injection & payloads:** `inject_list`, `inject_inspect`, `inject_attach`, `inject_status`, `inject_run`, `payload_list`, `payload_show`, `payload_run`, `inject_history`, `inject_detach`
- **Live runtime inspection:** `runtime_snapshot`, `runtime_set_value`, `runtime_inspect_symbol`, `runtime_class_hierarchy`, `runtime_threads`, `runtime_module_source`
- **Memory scanning & patching:** `memory_scan`, `memory_patch`
- **Dynamic analysis:** `dynamic_trace_script`, `dynamic_sample_live`, `dynamic_diff_snapshots`, `dynamic_gc_analysis`, `dynamic_capabilities`, `dynamic_bytecode_scan`, `dynamic_find_referrers`, `dynamic_watch_symbol`
- **Combined helpers:** `find_python_targets`, `detect_and_inspect`

Safety defaults:

- Project file and directory inputs reject absolute paths and traversal outside `--project`.
- `runtime_module_source` only reads source text from files inside `--project`.
- `inject_run` and `payload_run` require `yes=True` for code/payloads flagged by the CLI as potentially modifying target state; `runtime_set_value` and `memory_patch` always require `yes=True`.
- Default timeout is 60 seconds (live payload and trace calls scale with `timeout_ms` / `timeout_secs`).

## Tests

From the repository root:

```powershell
python -m unittest discover -s integrations/mcp -p "test_dynamic_analysis.py" -v
$env:PYHORNET_CLI = "C:\Tools\PyHornet\pyhornet.exe"
uv run --with mcp==2.3.0 python integrations/mcp/test_stdio.py
```

See also: [PyHornetMCP](../../README.md) · [PyHornet](https://github.com/cryptypus/PyHornet) · [PyHornet-SDK](https://github.com/cryptypus/PyHornet-SDK)
