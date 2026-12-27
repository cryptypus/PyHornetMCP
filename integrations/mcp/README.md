# PyHornet MCP Server

Runs the installed [PyHornet CLI](https://github.com/cryptypus/PyHornet/releases) over stdio and returns its JSON static-analysis reports to a local MCP client.

| Tool | Input | Report |
| --- | --- | --- |
| `inspect_project` | None | Manifests, packages, entry points, dependency graph, and issues in the configured project |
| `detect_file` | Project-relative `path` | Python packaging indicators, detected runtime, and confidence for one file |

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

On first launch, `uv` installs `mcp==2.3.0` in an isolated environment. Restart the client and call `inspect_project` or `detect_file` (for example, `path: "app.py"`).

- Absolute paths and paths escaping `--project` are rejected.
- Each CLI call has a 60-second timeout.

## Integration Test

From the repository root:

```powershell
$env:PYHORNET_CLI = "C:\Tools\PyHornet\pyhornet.exe"
uv run --with mcp==2.3.0 python integrations/mcp/test_stdio.py
```

See also: [PyHornetMCP](../../README.md) · [PyHornet](https://github.com/cryptypus/PyHornet) · [PyHornet-SDK](https://github.com/cryptypus/PyHornet-SDK)
