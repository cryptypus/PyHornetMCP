# /// script
# requires-python = ">=3.10"
# dependencies = ["mcp==2.3.0"]
# ///
"""Serve PyHornet CLI commands over MCP stdio."""

import argparse
import json
import subprocess
from pathlib import Path
from typing import Any

from mcp.server.mcpserver import MCPServer
from mcp.server.mcpserver.exceptions import ToolError

DEFAULT_TIMEOUT_SECS = 60.0
VALID_LEVELS = {"basic", "standard", "detailed", "deep"}
VALID_DEBUG_MODES = {"auto", "dap", "full_dap", "monitor", "launch_monitor"}


def _validate_pid(pid: int) -> None:
    if pid <= 0:
        raise ToolError("PID must be a positive integer.")


def _validate_limit(limit: int) -> None:
    if limit <= 0 or limit > 10000:
        raise ToolError("limit must be between 1 and 10000.")


def _resolve_project_file(project: Path, path: str) -> Path:
    if Path(path).anchor:
        raise ToolError("Supply a project-relative file path.")
    target = (project / path).resolve()
    if not target.is_relative_to(project) or not target.is_file():
        raise ToolError("Choose an existing file inside the configured project.")
    return target


def _resolve_project_dir(project: Path, path: str) -> Path:
    if Path(path).anchor:
        raise ToolError("Supply a project-relative directory path.")
    target = (project / path).resolve()
    if not target.is_relative_to(project) or not target.is_dir():
        raise ToolError("Choose an existing directory inside the configured project.")
    return target


def _wrap_list(data: Any) -> dict[str, Any]:
    if not isinstance(data, list):
        raise ToolError("PyHornet returned an unexpected report format.")
    return {"items": data, "count": len(data)}


def _require_dict(data: Any) -> dict[str, Any]:
    if not isinstance(data, dict):
        raise ToolError("PyHornet returned an unexpected report format.")
    return data


def _format_cli_error(label: str, exc: subprocess.CalledProcessError) -> str:
    detail = ""
    if exc.stdout:
        try:
            payload = json.loads(exc.stdout)
        except json.JSONDecodeError:
            payload = None
        if isinstance(payload, dict):
            msg = payload.get("exception_message") or payload.get("error")
            tb = payload.get("traceback")
            if msg and tb:
                detail = f"{msg}\n{tb}"
            elif msg:
                detail = str(msg)
    if not detail and exc.stderr:
        detail = exc.stderr.strip()
    if detail:
        if len(detail) > 600:
            detail = detail[:600] + "..."
        return f"PyHornet {label} failed (exit {exc.returncode}): {detail}"
    return f"PyHornet {label} exited with code {exc.returncode}."


def make_server(project: Path, cli: Path) -> MCPServer:
    server = MCPServer("PyHornet")

    def run_cli(args: list[str], *, timeout: float = DEFAULT_TIMEOUT_SECS) -> Any:
        label = " ".join(args[:2]) if len(args) >= 2 else (args[0] if args else "cli")
        try:
            result = subprocess.run(
                [str(cli), "--json", *args],
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=timeout,
                check=True,
            )
        except subprocess.TimeoutExpired as exc:
            raise ToolError(f"PyHornet {label} exceeded {int(timeout)} seconds.") from exc
        except subprocess.CalledProcessError as exc:
            raise ToolError(_format_cli_error(label, exc)) from exc
        try:
            return json.loads(result.stdout)
        except json.JSONDecodeError as exc:
            raise ToolError(f"PyHornet {label} returned invalid JSON: {exc}") from exc

    # --- Project & static analysis ---

    @server.tool()
    def inspect_project() -> dict[str, Any]:
        """Get manifests, dependencies, entry points and issues for the configured project."""
        return _require_dict(run_cli(["inspect", str(project)]))

    @server.tool()
    def detect_file(path: str) -> dict[str, Any]:
        """Detect Python source, bytecode or packaging in a project-relative file."""
        target = _resolve_project_file(project, path)
        return _require_dict(run_cli(["detect", str(target)]))

    # --- Discovery & diagnostics ---

    @server.tool()
    def scan_processes() -> dict[str, Any]:
        """Discover accessible running Python processes."""
        return _wrap_list(run_cli(["scan"]))

    @server.tool()
    def list_runtimes() -> dict[str, Any]:
        """Discover installed Python interpreters on this machine."""
        return _wrap_list(run_cli(["runtimes"]))

    @server.tool()
    def runtime_info(pid: int) -> dict[str, Any]:
        """Show detailed process modules, threads, and debug availability for a PID."""
        _validate_pid(pid)
        return _require_dict(run_cli(["runtime", "info", str(pid)]))

    @server.tool()
    def get_logs(limit: int = 50) -> dict[str, Any]:
        """View stored runtime event logs."""
        _validate_limit(limit)
        return _wrap_list(run_cli(["logs", "--limit", str(limit)]))

    @server.tool()
    def doctor() -> dict[str, Any]:
        """Run first-launch environment diagnostics."""
        return _require_dict(run_cli(["doctor"]))

    # --- Execution & workflows ---

    @server.tool()
    def launch_script(
        script: str,
        debug: bool = False,
        profile: bool = False,
        interpreter: str | None = None,
        level: str = "standard",
    ) -> dict[str, Any]:
        """Launch a project-relative Python script under managed run, debug, or profile mode."""
        if debug and profile:
            raise ToolError("Choose either debug=True or profile=True, not both.")
        norm_level = level.lower()
        if norm_level not in VALID_LEVELS:
            raise ToolError(f"Invalid level '{level}'. Choose one of: {sorted(VALID_LEVELS)}.")
        target = _resolve_project_file(project, script)
        args = ["launch", str(target), "--level", norm_level]
        if debug:
            args.append("--debug")
        if profile:
            args.append("--profile")
        if interpreter:
            args.extend(["--interpreter", interpreter])
        return _require_dict(run_cli(args))

    @server.tool()
    def workflow_list() -> dict[str, Any]:
        """List saved workflows and built-in templates."""
        return _wrap_list(run_cli(["workflow", "list"]))

    @server.tool()
    def workflow_run(target: str) -> dict[str, Any]:
        """Execute a saved workflow or built-in template by ID or name."""
        if not target.strip():
            raise ToolError("Supply a workflow ID or name.")
        return _require_dict(run_cli(["workflow", "run", target]))

    # --- Debugger ---

    @server.tool()
    def debug_processes() -> dict[str, Any]:
        """List running Python processes with authorization and debug compatibility status."""
        return _wrap_list(run_cli(["debug", "processes"]))

    @server.tool()
    def debug_inspect(pid: int | None = None, file: str | None = None) -> dict[str, Any]:
        """Inspect a running process (pid) or a project-relative executable/script (file)."""
        if (pid is None) == (file is None):
            raise ToolError("Specify exactly one of pid or file.")
        if pid is not None:
            _validate_pid(pid)
            return _require_dict(run_cli(["debug", "inspect", "--pid", str(pid)]))
        target = _resolve_project_file(project, file or "")
        return _require_dict(run_cli(["debug", "inspect", "--file", str(target)]))

    @server.tool()
    def debug_status(pid: int) -> dict[str, Any]:
        """Show authorization and active debug session status for a running PID."""
        _validate_pid(pid)
        return _require_dict(run_cli(["debug", "status", "--pid", str(pid)]))

    @server.tool()
    def debug_attach(pid: int) -> dict[str, Any]:
        """Attach to an already-running debuggable Python process."""
        _validate_pid(pid)
        return _require_dict(run_cli(["debug", "attach", "--pid", str(pid)]))

    @server.tool()
    def debug_sessions() -> dict[str, Any]:
        """List active or tracked PyHornet debug sessions."""
        return _wrap_list(run_cli(["debug", "sessions"]))

    @server.tool()
    def debug_detach(pid: int) -> dict[str, Any]:
        """Detach cleanly from an attached debug session without terminating the target."""
        _validate_pid(pid)
        return _require_dict(run_cli(["debug", "detach", "--pid", str(pid)]))

    @server.tool()
    def debug_launch(
        target: str,
        debuggable: bool = False,
        args: str | None = None,
        cwd: str | None = None,
        env: dict[str, str] | None = None,
        interpreter: str | None = None,
        mode: str = "auto",
        level: str = "standard",
        stop_on_entry: bool = False,
        break_on_exceptions: bool = False,
        external_console: bool = False,
        breakpoints: list[int] | None = None,
    ) -> dict[str, Any]:
        """Launch a project-relative Python script or supported executable under PyHornet debugging."""
        norm_mode = mode.lower()
        if norm_mode not in VALID_DEBUG_MODES:
            raise ToolError(f"Invalid mode '{mode}'. Choose one of: {sorted(VALID_DEBUG_MODES)}.")
        norm_level = level.lower()
        if norm_level not in VALID_LEVELS:
            raise ToolError(f"Invalid level '{level}'. Choose one of: {sorted(VALID_LEVELS)}.")
        resolved_target = _resolve_project_file(project, target)
        cmd = ["debug", "launch", str(resolved_target), "--mode", norm_mode, "--level", norm_level]
        if debuggable:
            cmd.append("--debuggable")
        if args is not None:
            cmd.append(f"--args={args}")
        if cwd is not None:
            cmd.extend(["--cwd", str(_resolve_project_dir(project, cwd))])
        if env:
            for key, value in env.items():
                if not key or "=" in key:
                    raise ToolError(f"Invalid environment variable key '{key}'.")
                cmd.extend(["--env", f"{key}={value}"])
        if interpreter:
            cmd.extend(["--interpreter", interpreter])
        if stop_on_entry:
            cmd.append("--stop-on-entry")
        if break_on_exceptions:
            cmd.append("--break-on-exceptions")
        if external_console:
            cmd.append("--external-console")
        if breakpoints:
            for line in breakpoints:
                if line <= 0:
                    raise ToolError("Breakpoint line numbers must be positive integers.")
                cmd.extend(["--bp", str(line)])
        return _require_dict(run_cli(cmd))

    # --- Runtime injection & payloads ---

    @server.tool()
    def inject_list() -> dict[str, Any]:
        """Discover running Python processes and show injection attachment availability."""
        return _wrap_list(run_cli(["inject", "list"]))

    @server.tool()
    def inject_inspect(pid: int) -> dict[str, Any]:
        """Inspect detailed process info and injection status before attaching."""
        _validate_pid(pid)
        return _require_dict(run_cli(["inject", "inspect", "--pid", str(pid)]))

    @server.tool()
    def inject_attach(pid: int) -> dict[str, Any]:
        """Attach to an accessible Python process for runtime execution."""
        _validate_pid(pid)
        return _require_dict(run_cli(["inject", "attach", "--pid", str(pid)]))

    @server.tool()
    def inject_status(pid: int | None = None) -> dict[str, Any]:
        """Show active runtime injection attachment session status."""
        args = ["inject", "status"]
        if pid is not None:
            _validate_pid(pid)
            args.extend(["--pid", str(pid)])
        return _wrap_list(run_cli(args))

    @server.tool()
    def inject_run(
        pid: int,
        code: str | None = None,
        file: str | None = None,
        timeout_ms: int = 15000,
        yes: bool = False,
    ) -> dict[str, Any]:
        """Execute inline Python code or a project-relative script inside a target process.

        Code that may modify target process state requires yes=True.
        """
        _validate_pid(pid)
        if (code is None) == (file is None):
            raise ToolError("Specify exactly one of code or file.")
        if timeout_ms <= 0:
            raise ToolError("timeout_ms must be a positive integer.")
        cmd = ["inject", "run", "--pid", str(pid), "--timeout-ms", str(timeout_ms)]
        if file is not None:
            cmd.extend(["--file", str(_resolve_project_file(project, file))])
        else:
            cmd.append(f"--code={code}")
        if yes:
            cmd.append("--yes")
        return _require_dict(run_cli(cmd, timeout=max(DEFAULT_TIMEOUT_SECS, timeout_ms / 1000.0 + 10.0)))

    @server.tool()
    def payload_list() -> dict[str, Any]:
        """List all premade and custom diagnostic payloads."""
        return _wrap_list(run_cli(["inject", "payloads", "list"]))

    @server.tool()
    def payload_show(payload_id: str) -> dict[str, Any]:
        """Display metadata and Python source of a payload."""
        if not payload_id.strip():
            raise ToolError("Supply a payload ID.")
        return _require_dict(run_cli(["inject", "payloads", "show", payload_id]))

    @server.tool()
    def payload_run(payload_id: str, pid: int, yes: bool = False) -> dict[str, Any]:
        """Execute a premade or custom payload against a running Python PID.

        Payloads that may modify target process state require yes=True.
        """
        _validate_pid(pid)
        if not payload_id.strip():
            raise ToolError("Supply a payload ID.")
        cmd = ["inject", "payloads", "run", payload_id, "--pid", str(pid)]
        if yes:
            cmd.append("--yes")
        return _require_dict(run_cli(cmd))

    @server.tool()
    def inject_history(limit: int = 30) -> dict[str, Any]:
        """View persisted runtime execution history."""
        _validate_limit(limit)
        return _wrap_list(run_cli(["inject", "history", "--limit", str(limit)]))

    @server.tool()
    def inject_detach(pid: int) -> dict[str, Any]:
        """Detach cleanly from a process without terminating it."""
        _validate_pid(pid)
        return _require_dict(run_cli(["inject", "detach", "--pid", str(pid)]))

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
