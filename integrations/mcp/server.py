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

from dynamic_analysis import (
    build_bytecode_scan_payload,
    build_capabilities_payload,
    build_class_hierarchy_payload,
    build_find_referrers_payload,
    build_gc_analysis_payload,
    build_inspect_symbol_payload,
    build_memory_patch_payload,
    build_memory_scan_payload,
    build_module_meta_payload,
    build_sample_live_payload,
    build_set_value_payload,
    build_snapshot_payload,
    build_threads_payload,
    build_watch_symbol_payload,
    diff_snapshots,
    parse_sentinel_json,
    run_dynamic_trace,
    temp_python_file,
)

DEFAULT_TIMEOUT_SECS = 60.0
VALID_LEVELS = {"basic", "standard", "detailed", "deep"}
VALID_DEBUG_MODES = {"auto", "dap", "full_dap", "monitor", "launch_monitor"}
VALID_VALUE_TYPES = {"any", "str", "int", "float", "bool"}
VALID_PATCH_LOCATIONS = {"module", "class", "instance", "dict", "list"}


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

    def run_payload(
        pid: int,
        code: str,
        *,
        timeout_ms: int = 15000,
        yes: bool = False,
    ) -> tuple[dict[str, Any], dict[str, Any]]:
        _validate_pid(pid)
        cmd = ["inject", "run", "--pid", str(pid), "--timeout-ms", str(timeout_ms)]
        with temp_python_file(code) as tmp_path:
            cmd.extend(["--file", str(tmp_path)])
            if yes:
                cmd.append("--yes")
            exec_res = _require_dict(
                run_cli(cmd, timeout=max(DEFAULT_TIMEOUT_SECS, timeout_ms / 1000.0 + 10.0))
            )
        if not exec_res.get("ok", True):
            msg = exec_res.get("exception_message") or exec_res.get("traceback") or "remote payload failed"
            raise ToolError(str(msg))
        try:
            parsed = parse_sentinel_json(exec_res.get("stdout", ""))
        except (ValueError, json.JSONDecodeError) as exc:
            raise ToolError(f"PyHornet payload returned invalid JSON: {exc}") from exc
        return exec_res, parsed

    # --- Live runtime inspection ---

    @server.tool()
    def runtime_snapshot(pid: int, timeout_ms: int = 15000) -> dict[str, Any]:
        """Capture modules (__main__ first), classes, functions, globals, and redacted strings from a live PID."""
        if timeout_ms <= 0:
            raise ToolError("timeout_ms must be a positive integer.")
        exec_res, parsed = run_payload(pid, build_snapshot_payload(), timeout_ms=timeout_ms)
        parsed["pid"] = pid
        parsed["duration_ms"] = exec_res.get("duration_ms", 0.0)
        parsed["captured_at"] = exec_res.get("timestamp", "")
        return parsed

    @server.tool()
    def runtime_set_value(
        pid: int,
        source: str,
        name: str,
        value_literal: str,
        yes: bool = False,
    ) -> dict[str, Any]:
        """Update a live literal value in __main__, module:<name>, or class:<module>.<Class>.

        Mutates live target state and requires yes=True.
        """
        if not yes:
            raise ToolError("runtime_set_value modifies live process state; pass yes=True to confirm.")
        if not source.strip() or not name.strip():
            raise ToolError("Supply non-empty source and name.")
        _, parsed = run_payload(pid, build_set_value_payload(source, name, value_literal), timeout_ms=10000, yes=True)
        return parsed

    @server.tool()
    def runtime_inspect_symbol(
        pid: int,
        source: str,
        name: str,
        max_items: int = 60,
    ) -> dict[str, Any]:
        """Safely inspect a dot-separated symbol path inside a live module/class without eval()."""
        if not source.strip() or not name.strip():
            raise ToolError("Supply non-empty source and name.")
        if max_items <= 0 or max_items > 300:
            raise ToolError("max_items must be between 1 and 300.")
        _, parsed = run_payload(pid, build_inspect_symbol_payload(source, name, max_items=max_items))
        return parsed

    @server.tool()
    def runtime_class_hierarchy(pid: int, module_filter: str | None = None) -> dict[str, Any]:
        """Inspect loaded user classes, bases, MRO, subclasses, methods, and source locations."""
        _, parsed = run_payload(pid, build_class_hierarchy_payload(module_filter=module_filter))
        return parsed

    @server.tool()
    def runtime_threads(pid: int) -> dict[str, Any]:
        """Capture active Python threads and their current stack frames from a live PID."""
        _, parsed = run_payload(pid, build_threads_payload())
        return parsed

    @server.tool()
    def runtime_module_source(pid: int, module_name: str, max_lines: int = 200) -> dict[str, Any]:
        """Fetch metadata and bounded source lines for a loaded module inside the configured project."""
        if not module_name.strip():
            raise ToolError("Supply a module name.")
        if max_lines <= 0 or max_lines > 1000:
            raise ToolError("max_lines must be between 1 and 1000.")
        _, meta = run_payload(pid, build_module_meta_payload(module_name))
        mod_file = meta.get("file")
        meta["source_available"] = False
        meta["source"] = None
        if isinstance(mod_file, str) and mod_file:
            resolved = Path(mod_file).resolve()
            if resolved.is_relative_to(project) and resolved.is_file():
                lines = resolved.read_text(encoding="utf-8", errors="replace").splitlines()
                meta["source_available"] = True
                meta["line_count"] = len(lines)
                meta["truncated"] = len(lines) > max_lines
                meta["source"] = "\n".join(lines[:max_lines])
        return meta

    # --- Live memory scanning & patching ---

    @server.tool()
    def memory_scan(
        pid: int,
        query: str = "",
        exact: bool = False,
        case_sensitive: bool = False,
        value_type: str = "any",
        narrow_to: list[dict[str, Any]] | None = None,
        timeout_ms: int = 20000,
    ) -> dict[str, Any]:
        """Scan live Python objects for strings, ints, floats, or bools (supports narrow_to from prior scans)."""
        norm_type = value_type.lower()
        if norm_type not in VALID_VALUE_TYPES:
            raise ToolError(f"Invalid value_type '{value_type}'. Choose one of: {sorted(VALID_VALUE_TYPES)}.")
        if timeout_ms <= 0:
            raise ToolError("timeout_ms must be a positive integer.")
        exec_res, parsed = run_payload(
            pid,
            build_memory_scan_payload(
                query,
                exact=exact,
                case_sensitive=case_sensitive,
                value_type=norm_type,
                narrow_to=narrow_to,
            ),
            timeout_ms=timeout_ms,
        )
        parsed["duration_ms"] = exec_res.get("duration_ms", 0.0)
        return parsed

    @server.tool()
    def memory_patch(
        pid: int,
        owner_id: str,
        location: str,
        key: str,
        value_type: str,
        new_value: str,
        yes: bool = False,
    ) -> dict[str, Any]:
        """Patch a specific live Python object reference returned by memory_scan or runtime_snapshot.

        Mutates live target memory and requires yes=True.
        """
        if not yes:
            raise ToolError("memory_patch modifies live process memory; pass yes=True to confirm.")
        if location not in VALID_PATCH_LOCATIONS:
            raise ToolError(f"Invalid location '{location}'. Choose one of: {sorted(VALID_PATCH_LOCATIONS)}.")
        norm_type = value_type.lower()
        if norm_type not in {"str", "int", "float", "bool"}:
            raise ToolError("value_type must be one of: str, int, float, bool.")
        if not owner_id.strip().isdigit():
            raise ToolError("owner_id must be a numeric object ID string.")
        _, parsed = run_payload(
            pid,
            build_memory_patch_payload(owner_id, location, key, norm_type, new_value),
            timeout_ms=10000,
            yes=True,
        )
        return parsed

    # --- Dynamic analysis ---

    @server.tool()
    def dynamic_trace_script(
        script: str,
        args: list[str] | None = None,
        cwd: str | None = None,
        interpreter: str | None = None,
        timeout_secs: float = 15.0,
        max_calls: int = 200,
        max_exceptions: int = 50,
        track_io: bool = True,
        include_stdlib: bool = False,
    ) -> dict[str, Any]:
        """Run a project-relative script under sys.settrace and sys.addaudithook for dynamic analysis.

        Returns call counts, caller->callee edges, caught/uncaught exceptions, audit events, and imports.
        """
        target = _resolve_project_file(project, script)
        work_dir = _resolve_project_dir(project, cwd) if cwd is not None else target.parent
        interp = interpreter
        if not interp:
            runtimes = run_cli(["runtimes"])
            if isinstance(runtimes, list) and runtimes and isinstance(runtimes[0], dict):
                interp = runtimes[0].get("executable_path")
        try:
            return run_dynamic_trace(
                target,
                cwd=work_dir,
                interpreter=interp,
                args=args,
                timeout_secs=timeout_secs,
                max_calls=max_calls,
                max_exceptions=max_exceptions,
                track_io=track_io,
                include_stdlib=include_stdlib,
            )
        except OSError as exc:
            raise ToolError(f"Failed to trace script: {exc}") from exc

    @server.tool()
    def dynamic_sample_live(
        pid: int,
        duration_ms: int = 1200,
        interval_ms: int = 25,
    ) -> dict[str, Any]:
        """Sample thread stacks and measure module/GC deltas in a live PID without sys.settrace overhead."""
        if duration_ms < 100 or duration_ms > 5000:
            raise ToolError("duration_ms must be between 100 and 5000.")
        if interval_ms < 10 or interval_ms > 250:
            raise ToolError("interval_ms must be between 10 and 250.")
        _, parsed = run_payload(
            pid,
            build_sample_live_payload(duration_ms=duration_ms, interval_ms=interval_ms),
            timeout_ms=duration_ms + 15000,
        )
        return parsed

    @server.tool()
    def dynamic_diff_snapshots(before: dict[str, Any], after: dict[str, Any]) -> dict[str, Any]:
        """Diff two runtime_snapshot dicts or two memory_scan dicts to highlight runtime state changes."""
        return diff_snapshots(before, after)

    @server.tool()
    def dynamic_gc_analysis(pid: int, top_n: int = 25) -> dict[str, Any]:
        """Analyze live heap objects by type, shallow size, GC generation counts, and user class instances."""
        if top_n < 5 or top_n > 100:
            raise ToolError("top_n must be between 5 and 100.")
        _, parsed = run_payload(pid, build_gc_analysis_payload(top_n=top_n))
        return parsed

    @server.tool()
    def dynamic_capabilities(pid: int) -> dict[str, Any]:
        """Report Python flags, sys.path, redacted env vars, and loaded network/exec/FFI/crypto modules."""
        _, parsed = run_payload(pid, build_capabilities_payload())
        return parsed

    @server.tool()
    def dynamic_bytecode_scan(
        pid: int,
        module_name: str | None = None,
        max_functions: int = 200,
    ) -> dict[str, Any]:
        """Scan live function code objects for URLs, paths, and dynamic/sensitive calls (works on frozen apps)."""
        if max_functions < 10 or max_functions > 500:
            raise ToolError("max_functions must be between 10 and 500.")
        _, parsed = run_payload(
            pid,
            build_bytecode_scan_payload(module_name=module_name, max_functions=max_functions),
        )
        return parsed

    @server.tool()
    def dynamic_find_referrers(
        pid: int,
        owner_id: str | None = None,
        source: str | None = None,
        name: str | None = None,
        max_results: int = 40,
    ) -> dict[str, Any]:
        """Find inbound GC referrers for a live object ID or module/class symbol."""
        if owner_id is None and (source is None or name is None):
            raise ToolError("Specify either owner_id or both source and name.")
        if max_results <= 0 or max_results > 150:
            raise ToolError("max_results must be between 1 and 150.")
        _, parsed = run_payload(
            pid,
            build_find_referrers_payload(
                owner_id=owner_id,
                source=source,
                name=name,
                max_results=max_results,
            ),
        )
        return parsed

    @server.tool()
    def dynamic_watch_symbol(
        pid: int,
        source: str,
        name: str,
        duration_ms: int = 1500,
        interval_ms: int = 100,
    ) -> dict[str, Any]:
        """Poll a live module/class symbol over a short window and return a change timeline."""
        if not source.strip() or not name.strip():
            raise ToolError("Supply non-empty source and name.")
        if duration_ms < 100 or duration_ms > 5000:
            raise ToolError("duration_ms must be between 100 and 5000.")
        if interval_ms < 25 or interval_ms > 1000:
            raise ToolError("interval_ms must be between 25 and 1000.")
        _, parsed = run_payload(
            pid,
            build_watch_symbol_payload(source, name, duration_ms=duration_ms, interval_ms=interval_ms),
            timeout_ms=duration_ms + 10000,
        )
        return parsed

    # --- Combined helpers ---

    @server.tool()
    def find_python_targets() -> dict[str, Any]:
        """Merge scan, debug_processes, and inject_list into a single table of live Python targets by PID."""
        merged: dict[int, dict[str, Any]] = {}
        for item in run_cli(["scan"]):
            if isinstance(item, dict) and isinstance(item.get("pid"), int):
                merged[item["pid"]] = dict(item)
        for item in run_cli(["debug", "processes"]):
            if isinstance(item, dict) and isinstance(item.get("pid"), int):
                entry = merged.setdefault(item["pid"], {"pid": item["pid"]})
                entry["attachment_compatible"] = item.get("attachment_compatible")
                entry["debug_authorization"] = item.get("authorization")
                entry.setdefault("base_name", item.get("base_name"))
                entry.setdefault("python_version", item.get("python_version"))
                entry.setdefault("executable_path", item.get("executable_path"))
        for item in run_cli(["inject", "list"]):
            if isinstance(item, dict) and isinstance(item.get("pid"), int):
                entry = merged.setdefault(item["pid"], {"pid": item["pid"]})
                entry["inject_attachable"] = item.get("attachable")
                entry["inject_status"] = item.get("status_detail")
        items = sorted(merged.values(), key=lambda x: x["pid"])
        return {"items": items, "count": len(items)}

    @server.tool()
    def detect_and_inspect(path: str) -> dict[str, Any]:
        """Run static detection and debug compatibility inspection on a project-relative file."""
        target = _resolve_project_file(project, path)
        return {
            "path": str(target),
            "detect": _require_dict(run_cli(["detect", str(target)])),
            "debug_inspect": _require_dict(run_cli(["debug", "inspect", "--file", str(target)])),
        }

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
