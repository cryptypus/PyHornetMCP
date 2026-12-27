# /// script
# requires-python = ">=3.10"
# dependencies = ["mcp==2.3.0"]
# ///
"""Serve PyHornet's static analysis reports over MCP stdio."""

import argparse
import json
import subprocess
from pathlib import Path
from typing import Any

from mcp.server.mcpserver import MCPServer
from mcp.server.mcpserver.exceptions import ToolError


def make_server(project: Path, cli: Path) -> MCPServer:
    server = MCPServer("PyHornet")

    def report(command: str, target: Path) -> dict[str, Any]:
        try:
            result = subprocess.run(
                [str(cli), "--json", command, str(target)],
                stdin=subprocess.DEVNULL,
                capture_output=True,
                timeout=60,
                check=True,
            )
        except subprocess.TimeoutExpired as exc:
            raise ToolError(f"PyHornet {command} exceeded 60 seconds.") from exc
        except subprocess.CalledProcessError as exc:
            raise ToolError(f"PyHornet {command} exited with code {exc.returncode}.") from exc
        data = json.loads(result.stdout)
        if not isinstance(data, dict):
            raise ToolError("PyHornet returned an unexpected report format.")
        return data

    @server.tool()
    def inspect_project() -> dict[str, Any]:
        """Get manifests, dependencies, entry points and issues for the configured project."""
        return report("inspect", project)

    @server.tool()
    def detect_file(path: str) -> dict[str, Any]:
        """Detect Python source, bytecode or packaging in a project-relative file."""
        if Path(path).anchor:
            raise ToolError("Supply a project-relative file path.")
        target = (project / path).resolve()
        if not target.is_relative_to(project) or not target.is_file():
            raise ToolError("Choose an existing file inside the configured project.")
        return report("detect", target)

    return server


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", required=True, type=Path)
    parser.add_argument("--cli", required=True, type=Path)
    args = parser.parse_args()
    if not args.project.is_dir():
        parser.error("--project must identify an existing directory")
    if not args.cli.is_file():
        parser.error("--cli must identify the installed PyHornet executable")
    make_server(args.project.resolve(), args.cli.resolve()).run(transport="stdio")


if __name__ == "__main__":
    main()
