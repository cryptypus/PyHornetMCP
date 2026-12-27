"""Opt-in runtime event collector supporting Basic, Standard, Detailed, and Deep levels."""

from __future__ import annotations

import datetime
import gc
import os
import sys
import threading
import uuid
import warnings
from typing import Any, Callable, Optional

from .protocol import IpcClient, redact_mapping

VALID_LEVELS = ("basic", "standard", "detailed", "deep")


class EventCollector:
    """Collects structured runtime events from an opt-in Python session."""

    def __init__(
        self,
        level: str = "standard",
        ipc: Optional[IpcClient] = None,
        sink: Optional[Callable[[dict[str, Any]], None]] = None,
        redact_secrets: bool = True,
    ) -> None:
        if level not in VALID_LEVELS:
            raise ValueError(f"Invalid instrumentation level: {level!r}")
        self.level = level
        self._ipc = ipc
        self._sink = sink
        self._redact = redact_secrets
        self.events: list[dict[str, Any]] = []
        self._lock = threading.Lock()
        self._active = False
        self._prev_showwarning = None
        self._gc_cb = None

    def emit(
        self,
        category: str,
        severity: str,
        message: str,
        *,
        module: Optional[str] = None,
        function: Optional[str] = None,
        source_file: Optional[str] = None,
        source_line: Optional[int] = None,
        metadata: Optional[dict[str, Any]] = None,
    ) -> dict[str, Any]:
        ev = {
            "id": str(uuid.uuid4()),
            "timestamp": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "category": category,
            "severity": severity,
            "pid": os.getpid(),
            "thread_id": threading.get_ident(),
            "module": module,
            "function": function,
            "source_file": source_file,
            "source_line": source_line,
            "message": message,
            "metadata": metadata or {},
        }
        with self._lock:
            self.events.append(ev)
        if self._sink is not None:
            self._sink(ev)
        if self._ipc is not None:
            try:
                self._ipc.send("runtime_event", ev)
            except OSError:
                pass
        return ev

    def start(self) -> None:
        if self._active:
            return
        self._active = True
        self.emit("app_lifecycle", "info", f"Instrumentation started (level={self.level})")

        if self.level in ("standard", "detailed", "deep"):
            self._prev_showwarning = warnings.showwarning
            warnings.showwarning = self._on_warning
            self._gc_cb = self._on_gc
            gc.callbacks.append(self._gc_cb)
            sys.setprofile(self._profile_hook)

        if self.level == "deep":
            sys.addaudithook(self._audit_hook)

    def stop(self) -> None:
        if not self._active:
            return
        self._active = False
        if sys.getprofile() == self._profile_hook:
            sys.setprofile(None)
        if self._prev_showwarning is not None:
            warnings.showwarning = self._prev_showwarning
            self._prev_showwarning = None
        if self._gc_cb is not None and self._gc_cb in gc.callbacks:
            gc.callbacks.remove(self._gc_cb)
            self._gc_cb = None
        self.emit("app_lifecycle", "info", "Instrumentation stopped")

    def _profile_hook(self, frame: Any, event: str, arg: Any) -> None:
        if not self._active:
            return
        code = frame.f_code
        filename = code.co_filename
        if "pyhornet_agent" in filename:
            return
        if event == "call":
            meta: dict[str, Any] = {}
            if self.level in ("detailed", "deep"):
                meta["locals"] = redact_mapping(dict(frame.f_locals), self._redact)
            self.emit(
                "function_execution",
                "debug",
                f"call {code.co_name}",
                module=frame.f_globals.get("__name__"),
                function=code.co_name,
                source_file=filename,
                source_line=frame.f_lineno,
                metadata=meta,
            )

    def _on_warning(self, message: Any, category: Any, filename: str, lineno: int, file: Any = None, line: Any = None) -> None:
        self.emit(
            "warning",
            "warn",
            f"{getattr(category, '__name__', 'Warning')}: {message}",
            source_file=filename,
            source_line=lineno,
        )
        if self._prev_showwarning is not None:
            self._prev_showwarning(message, category, filename, lineno, file, line)

    def _on_gc(self, phase: str, info: dict[str, Any]) -> None:
        if phase == "stop":
            self.emit("garbage_collection", "trace", f"GC gen {info.get('generation')}", metadata=dict(info))

    def _audit_hook(self, event: str, args: tuple[Any, ...]) -> None:
        if not self._active:
            return
        if event == "import":
            mod = str(args[0]) if args else ""
            self.emit("import", "info", f"import {mod}", module=mod)
        elif event in ("open", "os.remove", "os.rename"):
            target = str(args[0]) if args else ""
            self.emit("file_op", "debug", f"{event}: {target}", metadata={"target": target})
        elif event.startswith("socket."):
            self.emit("network_op", "debug", event, metadata={"args": [str(a)[:120] for a in args[:2]]})
