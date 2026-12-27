"""CLI entry point for launching a Python script under PyHornet instrumentation/profiling/debugging."""

from __future__ import annotations

import argparse
import json
import os
import runpy
import sys
from typing import Optional

from .attach_server import enable_attachment
from .dap_server import StdlibDapServer, has_debugpy
from .events import EventCollector
from .profiler import RuntimeProfiler
from .protocol import IpcClient


def _split_runner_and_script_args(argv: list[str]) -> tuple[list[str], list[str]]:
    """Split runner flags from target script arguments without consuming target flags."""
    if "--" in argv:
        idx = argv.index("--")
        return argv[:idx], argv[idx + 1 :]
    return argv, []


def _emit_ready_banner(payload: dict, ready_file: str) -> None:
    if ready_file:
        tmp = ready_file + ".tmp"
        with open(tmp, "w", encoding="utf-8") as fh:
            json.dump(payload, fh)
        os.replace(tmp, ready_file)
    else:
        print(json.dumps(payload), flush=True)


def main(argv: Optional[list[str]] = None) -> int:
    raw_argv = list(sys.argv[1:] if argv is None else argv)
    runner_argv, explicit_script_args = _split_runner_and_script_args(raw_argv)

    parser = argparse.ArgumentParser(prog="pyhornet-agent", add_help=False)
    parser.add_argument("script", help="Target Python script to execute")
    parser.add_argument("--level", default="standard", choices=["basic", "standard", "detailed", "deep"])
    parser.add_argument("--ipc-port", type=int, default=0)
    parser.add_argument("--profile", action="store_true")
    parser.add_argument("--profile-out", default="")
    parser.add_argument("--debug", action="store_true")
    parser.add_argument("--dap-port", type=int, default=0)
    parser.add_argument("--ready-file", default="")
    parser.add_argument("--stop-on-entry", action="store_true")
    parser.add_argument("--attachable", action="store_true", help="Start local PyHornet runtime eval bridge")
    parser.add_argument("--no-redact", action="store_true")
    args, remaining_args = parser.parse_known_args(runner_argv)

    script_args = explicit_script_args if explicit_script_args else remaining_args
    script_path = os.path.abspath(args.script)
    # Preserve the target application's original arguments verbatim.
    sys.argv = [script_path, *script_args]
    script_dir = os.path.dirname(script_path)
    if script_dir not in sys.path:
        sys.path.insert(0, script_dir)

    if args.attachable or ("--debuggable" in script_args and os.environ.get("PYHORNET_ENABLE_BRIDGE") == "1"):
        enable_attachment(script=script_path)

    if args.debug:
        if has_debugpy() and os.environ.get("PYHORNET_FORCE_STDLIB_DAP") != "1":
            import debugpy  # type: ignore

            host, bound_port = debugpy.listen(("127.0.0.1", args.dap_port))
            _emit_ready_banner(
                {"pyhornet_dap_ready": True, "backend": "debugpy", "host": host, "port": bound_port},
                args.ready_file,
            )
            debugpy.wait_for_client()
            runpy.run_path(script_path, run_name="__main__")
            return 0
        else:
            mirror_output = bool(args.ready_file)
            server = StdlibDapServer(
                script_path,
                port=args.dap_port,
                stop_on_entry=args.stop_on_entry,
                mirror_stdio_to_dap=mirror_output,
            )
            _emit_ready_banner(
                {
                    "pyhornet_dap_ready": True,
                    "backend": "pyhornet-stdlib-dap",
                    "host": "127.0.0.1",
                    "port": server.bound_port,
                },
                args.ready_file,
            )
            server.serve_once()
            return 0

    ipc = IpcClient(args.ipc_port) if args.ipc_port > 0 else None
    collector = EventCollector(level=args.level, ipc=ipc, redact_secrets=not args.no_redact)

    try:
        if args.profile:
            profiler = RuntimeProfiler(script_path)
            session = profiler.profile_callable(lambda: runpy.run_path(script_path, run_name="__main__"), name=os.path.basename(script_path))
            if args.profile_out:
                with open(args.profile_out, "w", encoding="utf-8") as fh:
                    json.dump(session, fh, indent=2)
            elif ipc is not None:
                ipc.send("profile_snapshot", session)
            else:
                print(json.dumps(session), flush=True)
        else:
            collector.start()
            try:
                runpy.run_path(script_path, run_name="__main__")
            finally:
                collector.stop()
    finally:
        if ipc is not None:
            ipc.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
