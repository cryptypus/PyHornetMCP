<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/banner-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/branding/banner-light.svg" />
    <img alt="PyHornet" src="assets/branding/banner-dark.svg" width="100%" />
  </picture>

  <br />

  <img alt="PyHornet Icon" src="assets/icons/pyhornet.svg" width="84" />

  <h1>PyHornetMCP</h1>

  <p><strong>Model Context Protocol (MCP) server for <a href="https://github.com/cryptypus/PyHornet">PyHornet</a>.</strong></p>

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
2. [uv](https://docs.astral.sh/uv/) (installs the pinned MCP SDK in an isolated environment on first launch)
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

Restart your client, then ask it to list the project's entry points (`inspect_project`) or inspect a file inside the project (`detect_file` on `app.py`).

## Tools

| Tool | Input | Output |
| --- | --- | --- |
| `inspect_project` | None | Manifests, packages, entry points, dependency graph, and issues for the configured `--project` |
| `detect_file` | Project-relative `path` | Python packaging indicators, detected runtime, and confidence score for one file |

- Runs read-only static analysis via `pyhornet --json inspect` and `pyhornet --json detect`.
- Rejects absolute paths and path traversal outside `--project`.
- Each analysis call enforces a 60-second timeout.

See [integrations/mcp/README.md](integrations/mcp/README.md) for the standalone MCP server reference.

## Development

To run the stdio integration test from the repository root:

```powershell
$env:PYHORNET_CLI = "C:\Tools\PyHornet\pyhornet.exe"
uv run --with mcp==2.3.0 python integrations/mcp/test_stdio.py
```

The [MCP integration workflow](.github/workflows/mcp.yml) builds `pyhornet-cli` on Windows and runs `integrations/mcp/test_stdio.py` against `examples/sample_app`.

## Related

- [PyHornet](https://github.com/cryptypus/PyHornet) — Windows-native Python runtime inspection, injection, and debugging CLI & Studio (see [docs](docs/README.md))
- [PyHornet-SDK](https://github.com/cryptypus/PyHornet-SDK) — zero-dependency sync & async Python SDK for the PyHornet CLI

## License

[MIT](LICENSE)
