"""Exercise the server and CLI together using the SDK's stdio client."""

import asyncio
import os
from pathlib import Path
import sys

from mcp import ClientSession, StdioServerParameters, stdio_client

EXPECTED_TOOLS = {
    "inspect_project",
    "detect_file",
    "scan_processes",
    "list_runtimes",
    "runtime_info",
    "get_logs",
    "doctor",
    "launch_script",
    "workflow_list",
    "workflow_run",
    "debug_processes",
    "debug_inspect",
    "debug_status",
    "debug_attach",
    "debug_sessions",
    "debug_detach",
    "debug_launch",
    "inject_list",
    "inject_inspect",
    "inject_attach",
    "inject_status",
    "inject_run",
    "payload_list",
    "payload_show",
    "payload_run",
    "inject_history",
    "inject_detach",
    "runtime_snapshot",
    "runtime_set_value",
    "runtime_inspect_symbol",
    "runtime_class_hierarchy",
    "runtime_threads",
    "runtime_module_source",
    "memory_scan",
    "memory_patch",
    "dynamic_trace_script",
    "dynamic_sample_live",
    "dynamic_diff_snapshots",
    "dynamic_gc_analysis",
    "dynamic_capabilities",
    "dynamic_bytecode_scan",
    "dynamic_find_referrers",
    "dynamic_watch_symbol",
    "find_python_targets",
    "detect_and_inspect",
}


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
            assert {tool.name for tool in tools.tools} == EXPECTED_TOOLS

            # Static project & file analysis
            project_report = await session.call_tool("inspect_project", {})
            assert not project_report.is_error, project_report.content
            assert "pyproject.toml" in project_report.structured_content["detected_manifests"]

            file_report = await session.call_tool("detect_file", {"path": "app.py"})
            assert not file_report.is_error, file_report.content
            assert file_report.structured_content["file_size"] == (project / "app.py").stat().st_size

            # Path confinement
            outside = await session.call_tool("detect_file", {"path": "../../README.md"})
            assert outside.is_error
            assert "inside the configured project" in str(outside.content)

            # Discovery & diagnostics (wrapped list objects and dicts)
            for list_tool in (
                "scan_processes",
                "list_runtimes",
                "workflow_list",
                "get_logs",
                "debug_processes",
                "debug_sessions",
                "inject_list",
                "payload_list",
                "inject_history",
            ):
                res = await session.call_tool(list_tool, {})
                assert not res.is_error, (list_tool, res.content)
                assert isinstance(res.structured_content["items"], list)
                assert res.structured_content["count"] == len(res.structured_content["items"])

            doc = await session.call_tool("doctor", {})
            assert not doc.is_error, doc.content
            assert "architecture" in doc.structured_content

            # Debug file inspection
            dbg_file = await session.call_tool("debug_inspect", {"file": "app.py"})
            assert not dbg_file.is_error, dbg_file.content
            assert dbg_file.structured_content["supported"] is True

            # Payload show
            payload = await session.call_tool("payload_show", {"payload_id": "runtime-info"})
            assert not payload.is_error, payload.content
            assert payload.structured_content["id"] == "runtime-info"

            # Argument validation
            bad_debug = await session.call_tool("debug_inspect", {})
            assert bad_debug.is_error
            bad_inject = await session.call_tool("inject_run", {"pid": 1})
            assert bad_inject.is_error
            bad_pid = await session.call_tool("runtime_info", {"pid": 0})
            assert bad_pid.is_error


if __name__ == "__main__":
    asyncio.run(smoke_test())
