<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/banner-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/branding/banner-light.svg" />
    <img alt="PyHornet" src="assets/branding/banner-dark.svg" width="100%" />
  </picture>

  <br />

  <img alt="PyHornet Icon" src="assets/icons/pyhornet.svg" width="84" />

  <h1>PyHornetMCP</h1>

  <p><strong>Model Context Protocol (MCP) server for the <a href="https://github.com/cryptypus/PyHornet">PyHornet</a> CLI.</strong></p>

  <p>
    <img alt="Platform" src="https://img.shields.io/badge/PLATFORM-WINDOWS%20X64-2563eb?style=for-the-badge&labelColor=2b313a" />
    <a href="https://github.com/cryptypus/PyHornet"><img alt="PyHornet" src="https://img.shields.io/badge/PYHORNET-V0.2.0-10b981?style=for-the-badge&labelColor=2b313a" /></a>
    <a href="https://github.com/cryptypus/PyHornet-SDK"><img alt="Python SDK" src="https://img.shields.io/badge/PYTHON%20SDK-PYHORNET--SDK-3776AB?style=for-the-badge&logo=python&logoColor=white&labelColor=2b313a" /></a>
    <a href="LICENSE"><img alt="License" src="https://img.shields.io/badge/LICENSE-MIT-64748b?style=for-the-badge&labelColor=2b313a" /></a>
  </p>

  <p>
    <img alt="Python" src="https://img.shields.io/badge/Python-3.10+-3776AB?style=flat-square&logo=python&logoColor=white&labelColor=1c2026" />
    <img alt="MCP" src="https://img.shields.io/badge/MCP-2.3.0-7c3aed?style=flat-square&labelColor=1c2026" />
    <img alt="Transport" src="https://img.shields.io/badge/Transport-stdio-0284c7?style=flat-square&labelColor=1c2026" />
    <a href="https://github.com/cryptypus/PyHornet"><img alt="PyHornet CLI" src="https://img.shields.io/badge/Backend-PyHornet%20CLI-b7410e?style=flat-square&logo=rust&logoColor=white&labelColor=1c2026" /></a>
    <img alt="uv" src="https://img.shields.io/badge/Runner-uv-DE5FE9?style=flat-square&labelColor=1c2026" />
  </p>

  <p>
    <a href="#install">Install</a> ·
    <a href="#setup">Setup</a> ·
    <a href="#tools">Tools</a> ·
    <a href="#development">Development</a> ·
    <a href="https://github.com/cryptypus/PyHornet">PyHornet</a> ·
    <a href="https://github.com/cryptypus/PyHornet-SDK">Python SDK</a>
  </p>
</div>

---

## Install

Requires:

1. [PyHornet CLI](https://github.com/cryptypus/PyHornet/releases) (`pyhornet.exe`)
2. [uv](https://docs.astral.sh/uv/) (installs `mcp==2.3.0` in an isolated environment on first launch)
3. A local checkout of this repository:

```powershell
git clone https://github.com/cryptypus/PyHornetMCP.git
```

## Setup

Add `pyhornet` to your MCP client's stdio server configuration, substituting the absolute paths to your checkout, `pyhornet.exe`, and target project directory:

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

Restart your client to expose all 27 PyHornet CLI tools over stdio.

## Tools

Exposes every non-interactive `pyhornet` CLI command (`pyhornet inject console` is interactive and intentionally omitted). List-valued commands return `{"items": [...], "count": N}` so every tool returns a structured JSON object.

### Project & Static Analysis

| Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `inspect_project` | `pyhornet inspect <project>` | Manifests, dependencies, entry points, and issues |
| `detect_file` | `pyhornet detect <path>` | Packaging indicators, runtime, and confidence for a project-relative file |

### Discovery & Diagnostics

| Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `scan_processes` | `pyhornet scan` | Discover accessible running Python processes |
| `list_runtimes` | `pyhornet runtimes` | Discover installed Python interpreters |
| `runtime_info` | `pyhornet runtime info <pid>` | Modules, threads, and debug availability for a PID |
| `get_logs` | `pyhornet logs --limit <n>` | Stored runtime event logs |
| `doctor` | `pyhornet doctor` | Environment diagnostics |

### Execution & Workflows

| Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `launch_script` | `pyhornet launch <script>` | Run, debug (`debug=True`), or profile (`profile=True`) a project-relative script |
| `workflow_list` | `pyhornet workflow list` | List saved workflows and built-in templates |
| `workflow_run` | `pyhornet workflow run <target>` | Execute a workflow by ID or name |

### Debugging

| Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `debug_processes` | `pyhornet debug processes` | List Python processes with authorization and compatibility |
| `debug_inspect` | `pyhornet debug inspect` | Inspect a running `pid` or project-relative `file` |
| `debug_status` | `pyhornet debug status --pid` | Authorization and active session status for a PID |
| `debug_attach` | `pyhornet debug attach --pid` | Attach to a debuggable running process |
| `debug_sessions` | `pyhornet debug sessions` | List active/tracked debug sessions |
| `debug_detach` | `pyhornet debug detach --pid` | Detach without terminating the target |
| `debug_launch` | `pyhornet debug launch <target>` | Launch a project-relative script/exe with args, env, cwd, and breakpoints |

### Runtime Injection & Payloads

| Tool | CLI Equivalent | Purpose |
| --- | --- | --- |
| `inject_list` | `pyhornet inject list` | List Python processes and attachment availability |
| `inject_inspect` | `pyhornet inject inspect --pid` | Inspect process info before attaching |
| `inject_attach` | `pyhornet inject attach --pid` | Attach for runtime code execution |
| `inject_status` | `pyhornet inject status [--pid]` | Show active attachment session status |
| `inject_run` | `pyhornet inject run --pid` | Execute inline `code` or a project-relative `file` (`yes=True` for state-changing code) |
| `payload_list` | `pyhornet inject payloads list` | List built-in and custom diagnostic payloads |
| `payload_show` | `pyhornet inject payloads show <id>` | Show payload metadata and Python source |
| `payload_run` | `pyhornet inject payloads run <id> --pid` | Run a payload (`yes=True` for state-changing payloads) |
| `inject_history` | `pyhornet inject history --limit <n>` | Persisted runtime execution history |
| `inject_detach` | `pyhornet inject detach --pid` | Detach without terminating the target |

### Safety

- File and directory arguments (`detect_file`, `launch_script`, `debug_inspect`, `debug_launch`, `inject_run`) must be relative to `--project`; absolute paths and traversal outside `--project` are rejected.
- `inject_run` and `payload_run` keep the CLI's state-modification guard enabled unless `yes=True` is explicitly passed.
- Each CLI call runs with a 60-second default timeout (for `inject_run`, `max(60s, timeout_ms/1000 + 10s)`).

See [integrations/mcp/README.md](integrations/mcp/README.md) for the standalone reference.

## Development

To run the stdio integration test from the repository root:

```powershell
$env:PYHORNET_CLI = "C:\Tools\PyHornet\pyhornet.exe"
uv run --with mcp==2.3.0 python integrations/mcp/test_stdio.py
```

The [MCP integration workflow](.github/workflows/mcp.yml) downloads the latest `PyHornet` portable CLI release on Windows and runs `integrations/mcp/test_stdio.py` against `examples/sample_app`.

## Related

- [PyHornet](https://github.com/cryptypus/PyHornet) — Windows-native Python runtime inspection, injection, and debugging CLI & Studio (see [docs](https://github.com/cryptypus/PyHornet/tree/main/docs))
- [PyHornet-SDK](https://github.com/cryptypus/PyHornet-SDK) — zero-dependency sync & async Python SDK for the PyHornet CLI

## License

[MIT](LICENSE)
