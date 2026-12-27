"""Pure-stdlib profiler producing function/module/thread stats, flame trees, and memory snapshots."""

from __future__ import annotations

import cProfile
import datetime
import os
import pstats
import sys
import threading
import time
import tracemalloc
import uuid
from typing import Any, Callable


class RuntimeProfiler:
    """Profiles a Python callable or script and exports a PyHornet `ProfileSession` dict."""

    def __init__(self, script_path: str, capture_memory: bool = True) -> None:
        self.script_path = script_path
        self.capture_memory = capture_memory

    def profile_callable(self, fn: Callable[[], Any], name: str = "profile-session") -> dict[str, Any]:
        started_at = datetime.datetime.now(datetime.timezone.utc).isoformat()
        samples: list[dict[str, Any]] = []
        stop_evt = threading.Event()
        start_ns = time.perf_counter_ns()

        if self.capture_memory and not tracemalloc.is_tracing():
            tracemalloc.start()

        def sampler() -> None:
            while not stop_evt.is_set():
                elapsed_ms = (time.perf_counter_ns() - start_ns) // 1_000_000
                cur_mem = tracemalloc.get_traced_memory()[0] if tracemalloc.is_tracing() else 0
                samples.append(
                    {
                        "timestamp_ms": int(elapsed_ms),
                        "cpu_percent": 0.0,
                        "memory_bytes": int(cur_mem),
                    }
                )
                stop_evt.wait(0.05)

        sampler_thread = threading.Thread(target=sampler, daemon=True)
        sampler_thread.start()

        profiler = cProfile.Profile()
        profiler.enable()
        try:
            fn()
        finally:
            profiler.disable()
            stop_evt.set()
            sampler_thread.join(timeout=1.0)

        duration_ms = (time.perf_counter_ns() - start_ns) / 1_000_000.0
        peak_mem = 0
        if self.capture_memory and tracemalloc.is_tracing():
            _, peak_mem = tracemalloc.get_traced_memory()
            tracemalloc.stop()

        stats = pstats.Stats(profiler)
        functions = []
        modules_acc: dict[str, dict[str, Any]] = {}
        flame_children = []

        for (filename, lineno, func_name), (cc, nc, tt, ct, _callers) in stats.stats.items():
            if "pyhornet_agent" in filename:
                continue
            mod_name = os.path.splitext(os.path.basename(filename))[0] if filename else "<builtin>"
            total_ms = ct * 1000.0
            self_ms = tt * 1000.0
            avg_ms = total_ms / max(nc, 1)
            functions.append(
                {
                    "function_name": func_name,
                    "module": mod_name,
                    "file": filename,
                    "line": int(lineno),
                    "call_count": int(nc),
                    "total_time_ms": round(total_ms, 4),
                    "self_time_ms": round(self_ms, 4),
                    "avg_time_ms": round(avg_ms, 4),
                }
            )
            mod_entry = modules_acc.setdefault(
                mod_name,
                {"module": mod_name, "call_count": 0, "total_time_ms": 0.0, "self_time_ms": 0.0},
            )
            mod_entry["call_count"] += int(nc)
            mod_entry["total_time_ms"] += total_ms
            mod_entry["self_time_ms"] += self_ms

        functions.sort(key=lambda item: item["total_time_ms"], reverse=True)
        for item in functions[:25]:
            flame_children.append(
                {
                    "name": f"{item['module']}.{item['function_name']}",
                    "value_ms": item["total_time_ms"],
                    "calls": item["call_count"],
                    "children": [],
                }
            )

        modules = sorted(
            (
                {
                    "module": m["module"],
                    "call_count": m["call_count"],
                    "total_time_ms": round(m["total_time_ms"], 4),
                    "self_time_ms": round(m["self_time_ms"], 4),
                }
                for m in modules_acc.values()
            ),
            key=lambda m: m["total_time_ms"],
            reverse=True,
        )

        threads = [
            {
                "thread_id": threading.get_ident(),
                "thread_name": threading.current_thread().name,
                "call_count": sum(f["call_count"] for f in functions),
                "total_time_ms": round(duration_ms, 4),
            }
        ]

        return {
            "id": str(uuid.uuid4()),
            "name": name,
            "script_path": self.script_path,
            "interpreter_path": sys.executable,
            "started_at": started_at,
            "duration_ms": round(duration_ms, 4),
            "peak_memory_bytes": int(peak_mem),
            "functions": functions[:200],
            "modules": modules[:100],
            "threads": threads,
            "flame_root": {
                "name": os.path.basename(self.script_path) or "root",
                "value_ms": round(duration_ms, 4),
                "calls": 1,
                "children": flame_children,
            },
            "samples": samples,
        }
