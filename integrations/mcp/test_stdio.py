"""Exercise the server and CLI together using the SDK's stdio client."""

import asyncio
import os
from pathlib import Path
import sys

from mcp import ClientSession, StdioServerParameters, stdio_client


async def smoke_test() -> None:
    script = Path(__file__).resolve().with_name("server.py")
    project = script.parents[2] / "examples" / "sample_app"
    params = StdioServerParameters(
        command=sys.executable,
        args=[str(script), "--cli", os.environ["PYHORNET_CLI"], "--project", str(project)],
    )
    async with stdio_client(params) as (reader, writer):
        async with ClientSession(reader, writer) as session:
            await session.initialize()
            tools = await session.list_tools()
            assert {tool.name for tool in tools.tools} == {"inspect_project", "detect_file"}
            project_report = await session.call_tool("inspect_project", {})
            assert not project_report.is_error, project_report.content
            assert "pyproject.toml" in project_report.structured_content["detected_manifests"]
            file_report = await session.call_tool("detect_file", {"path": "app.py"})
            assert not file_report.is_error, file_report.content
            assert file_report.structured_content["file_size"] == (project / "app.py").stat().st_size
            outside = await session.call_tool("detect_file", {"path": "../../README.md"})
            assert outside.is_error
            assert "inside the configured project" in str(outside.content)


if __name__ == "__main__":
    asyncio.run(smoke_test())
