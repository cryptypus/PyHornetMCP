# PyHornet MCP server

The server runs the installed PyHornet CLI and returns its JSON reports to a local MCP client.

| Tool | Input | Report |
| --- | --- | --- |
| `inspect_project` | None | Manifests, packages, entry points, dependency graph and issues in the configured project |
| `detect_file` | Project-relative `path` | Python packaging indicators, detected runtime and confidence for one file |

Install the [PyHornet CLI](../../README.md#install) and [uv](https://docs.astral.sh/uv/). In your client's stdio server configuration, substitute the absolute paths for your checkout, CLI executable and project directory. Use a project whose analysis reports you want to share with the client.

```json
{
  "mcpServers": {
    "pyhornet": {
      "command": "uv",
      "args": [
        "run", "--script", "C:/src/PyHornet/integrations/mcp/server.py",
        "--cli", "C:/Tools/PyHornet/pyhornet.exe",
        "--project", "C:/src/my-app"
      ]
    }
  }
}
```

On first launch, uv installs the pinned MCP SDK in an isolated environment. Restart the client and ask it to list the project's entry points or call `detect_file` on `app.py`. Each analysis has a 60-second timeout.

To run the integration test from the repository root, set `PYHORNET_CLI` to the absolute path of the executable and run `uv run --with mcp==2.3.0 python integrations/mcp/test_stdio.py`.
