"""Pure-stdlib Debug Adapter Protocol (DAP) server built on Python's `bdb`.

Provides full breakpoints, stepping, stack frames, nested variable inspection,
variable modification (`setVariable`), and expression evaluation (`evaluate`)
even when `debugpy` is not installed in the target interpreter.
"""

from __future__ import annotations

import bdb
import ctypes
import importlib.util
import json
import os
import runpy
import socket
import sys
import threading
import traceback
from typing import Any, Optional


def has_debugpy() -> bool:
    return importlib.util.find_spec("debugpy") is not None


class _PyHornetBdb(bdb.Bdb):
    def __init__(self, adapter: "StdlibDapServer") -> None:
        super().__init__()
        self._adapter = adapter
        self._resume_event = threading.Event()
        self._next_action = "continue"
        self.current_frame: Optional[Any] = None
        self.current_stack: list[tuple[Any, int]] = []
        self._pause_requested = False
        self._mode = "continue"

    def request_pause(self) -> None:
        self._pause_requested = True

    def resume(self, action: str) -> None:
        self._next_action = action
        self._mode = action
        self._resume_event.set()

    def run_script(self, script_path: str, stop_on_entry: bool) -> None:
        with open(script_path, "r", encoding="utf-8") as fh:
            source = fh.read()
        code = compile(source, script_path, "exec")
        globs = {
            "__name__": "__main__",
            "__file__": script_path,
            "__package__": None,
            "__builtins__": __builtins__,
        }
        self.reset()
        self._mode = "step_in" if stop_on_entry else "continue"
        if stop_on_entry:
            self.set_step()
        else:
            self.set_continue()
        sys.settrace(self.trace_dispatch)
        try:
            exec(code, globs, globs)
        except bdb.BdbQuit:
            pass
        finally:
            self.quitting = True
            sys.settrace(None)

    def set_continue(self) -> None:
        # Keep trace_dispatch installed even when no breakpoints are set so `pause()` works reliably.
        self._set_stopinfo(self.botframe, None, -1)

    def user_line(self, frame: Any) -> None:
        fname = frame.f_code.co_filename
        if "pyhornet_agent" in fname or fname.startswith("<"):
            return
        hit_bp = self.break_here(frame)
        if not hit_bp and not self._pause_requested and self._mode == "continue":
            return
        reason = "breakpoint" if hit_bp else ("pause" if self._pause_requested else "step")
        self._pause_requested = False
        self._wait_while_paused(frame, reason)

    def user_exception(self, frame: Any, exc_info: Any) -> None:
        fname = frame.f_code.co_filename
        if "pyhornet_agent" in fname or fname.startswith("<"):
            return
        if not self._adapter.break_on_exceptions:
            return
        exc_type, exc_value, exc_tb = exc_info
        exc_name = getattr(exc_type, "__name__", str(exc_type))
        exc_msg = str(exc_value)
        tb_text = "".join(traceback.format_exception(exc_type, exc_value, exc_tb))
        self._adapter.send_event(
            "output",
            {
                "category": "stderr",
                "output": f"[exception] {exc_name}: {exc_msg}\n",
                "exceptionType": exc_name,
                "exceptionMessage": exc_msg,
                "traceback": tb_text,
                "file": fname,
                "line": frame.f_lineno,
            },
        )
        self._wait_while_paused(
            frame,
            "exception",
            extra={
                "description": f"{exc_name}: {exc_msg}",
                "text": tb_text,
                "exceptionType": exc_name,
                "exceptionMessage": exc_msg,
            },
        )

    def _wait_while_paused(self, frame: Any, reason: str, extra: Optional[dict[str, Any]] = None) -> None:
        self.current_frame = frame
        stack, _ = self.get_stack(frame, None)
        self.current_stack = list(reversed(stack))
        self._adapter.reset_var_refs()
        self._resume_event.clear()
        body: dict[str, Any] = {
            "reason": reason,
            "threadId": threading.get_ident(),
            "allThreadsStopped": True,
        }
        if extra:
            body.update(extra)
        self._adapter.send_event("stopped", body)
        self._resume_event.wait()
        action = self._next_action
        if action == "next":
            self.set_next(frame)
        elif action == "step_in":
            self.set_step()
        elif action == "step_out":
            self.set_return(frame)
        elif action == "quit":
            self.set_quit()
        else:
            self.set_continue()


class _DapTeeStream:
    """Forwards writes to the original stdout/stderr while also mirroring output as DAP events."""

    def __init__(self, original: Any, adapter: "StdlibDapServer", category: str) -> None:
        self._orig = original
        self._adapter = adapter
        self._category = category
        self._lock = threading.Lock()
        self.encoding = getattr(original, "encoding", "utf-8") or "utf-8"

    def write(self, data: str) -> int:
        if not data:
            return 0
        written = len(data)
        if self._orig is not None:
            try:
                res = self._orig.write(data)
                if isinstance(res, int):
                    written = res
                self._orig.flush()
            except Exception:
                pass
        with self._lock:
            self._adapter.send_event("output", {"category": self._category, "output": str(data)})
        return written

    def writelines(self, lines: Any) -> None:
        for line in lines:
            self.write(line)

    def flush(self) -> None:
        if self._orig is not None:
            try:
                self._orig.flush()
            except Exception:
                pass

    def isatty(self) -> bool:
        if self._orig is not None:
            try:
                return bool(self._orig.isatty())
            except Exception:
                return False
        return False

    def __getattr__(self, name: str) -> Any:
        if self._orig is None:
            raise AttributeError(name)
        return getattr(self._orig, name)


class StdlibDapServer:
    """Single-session local DAP server speaking Content-Length framed JSON over TCP."""

    def __init__(
        self,
        script_path: str,
        host: str = "127.0.0.1",
        port: int = 0,
        stop_on_entry: bool = False,
        mirror_stdio_to_dap: bool = False,
    ) -> None:
        self.script_path = os.path.abspath(script_path)
        self.host = host
        self.port = port
        self.stop_on_entry = stop_on_entry
        self.mirror_stdio_to_dap = mirror_stdio_to_dap
        self.break_on_exceptions = False
        self._seq = 1
        self._send_lock = threading.Lock()
        self._conn: Optional[socket.socket] = None
        self._server_sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self._server_sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self._server_sock.bind((host, port))
        self._server_sock.listen(1)
        self.bound_port = self._server_sock.getsockname()[1]
        self._bdb = _PyHornetBdb(self)
        self._var_refs: dict[int, Any] = {}
        self._next_var_ref = 100
        self._started = False
        self._script_thread: Optional[threading.Thread] = None

    def reset_var_refs(self) -> None:
        self._var_refs.clear()
        self._next_var_ref = 100

    def _alloc_var_ref(self, obj: Any) -> int:
        ref = self._next_var_ref
        self._next_var_ref += 1
        self._var_refs[ref] = obj
        return ref

    def send_message(self, msg: dict[str, Any]) -> None:
        if self._conn is None:
            return
        with self._send_lock:
            msg["seq"] = self._seq
            self._seq += 1
            body = json.dumps(msg, default=str).encode("utf-8")
            header = f"Content-Length: {len(body)}\r\n\r\n".encode("ascii")
            try:
                self._conn.sendall(header + body)
            except OSError:
                pass

    def send_event(self, event: str, body: Optional[dict[str, Any]] = None) -> None:
        self.send_message({"type": "event", "event": event, "body": body or {}})

    def _send_response(self, req: dict[str, Any], success: bool = True, body: Optional[dict[str, Any]] = None, message: Optional[str] = None) -> None:
        resp: dict[str, Any] = {
            "type": "response",
            "request_seq": req.get("seq", 0),
            "success": success,
            "command": req.get("command", ""),
        }
        if body is not None:
            resp["body"] = body
        if message is not None:
            resp["message"] = message
        self.send_message(resp)

    def serve_once(self) -> None:
        try:
            self._conn, _ = self._server_sock.accept()
            buf = b""
            while True:
                chunk = self._conn.recv(4096)
                if not chunk:
                    break
                buf += chunk
                while True:
                    sep = buf.find(b"\r\n\r\n")
                    if sep == -1:
                        break
                    header_text = buf[:sep].decode("ascii", errors="replace")
                    content_len = 0
                    for line in header_text.split("\r\n"):
                        if line.lower().startswith("content-length:"):
                            content_len = int(line.split(":", 1)[1].strip())
                    total = sep + 4 + content_len
                    if len(buf) < total:
                        break
                    body = buf[sep + 4 : total]
                    buf = buf[total:]
                    req = json.loads(body.decode("utf-8"))
                    if not self._handle_request(req):
                        return
        finally:
            self._bdb.resume("quit")
            if self._conn is not None:
                try:
                    self._conn.close()
                except OSError:
                    pass
            try:
                self._server_sock.close()
            except OSError:
                pass

    def _launch_script_thread(self) -> None:
        if self._started:
            return
        self._started = True

        def target() -> None:
            orig_out = sys.stdout
            orig_err = sys.stderr
            if self.mirror_stdio_to_dap:
                sys.stdout = _DapTeeStream(orig_out, self, "stdout")  # type: ignore[assignment]
                sys.stderr = _DapTeeStream(orig_err, self, "stderr")  # type: ignore[assignment]
            try:
                self._bdb.run_script(self.script_path, self.stop_on_entry)
            except Exception as exc:
                tb_text = traceback.format_exc()
                self.send_event(
                    "output",
                    {
                        "category": "stderr",
                        "output": f"{type(exc).__name__}: {exc}\n",
                        "exceptionType": type(exc).__name__,
                        "exceptionMessage": str(exc),
                        "traceback": tb_text,
                    },
                )
            finally:
                if self.mirror_stdio_to_dap:
                    try:
                        sys.stdout.flush()
                        sys.stderr.flush()
                    except Exception:
                        pass
                    sys.stdout = orig_out
                    sys.stderr = orig_err
                self.send_event("terminated", {})

        self._script_thread = threading.Thread(target=target, name="PyHornetDebugTarget", daemon=True)
        self._script_thread.start()

    def _handle_request(self, req: dict[str, Any]) -> bool:
        cmd = req.get("command", "")
        args = req.get("arguments") or {}

        if cmd == "initialize":
            self._send_response(
                req,
                True,
                {
                    "supportsConfigurationDoneRequest": True,
                    "supportsSetVariable": True,
                    "supportsFunctionBreakpoints": True,
                    "supportsConditionalBreakpoints": True,
                    "supportsEvaluateForHovers": True,
                },
            )
            self.send_event("initialized", {})
        elif cmd == "launch":
            if args.get("program"):
                self.script_path = os.path.abspath(args["program"])
            if "stopOnEntry" in args:
                self.stop_on_entry = bool(args["stopOnEntry"])
            self._send_response(req, True)
        elif cmd == "setBreakpoints":
            src_path = os.path.abspath(args.get("source", {}).get("path", self.script_path))
            self._bdb.clear_all_file_breaks(src_path)
            verified = []
            for bp in args.get("breakpoints", []):
                line = int(bp.get("line", 1))
                cond = bp.get("condition")
                err = self._bdb.set_break(src_path, line, cond=cond)
                verified.append({"verified": err is None, "line": line})
            self._send_response(req, True, {"breakpoints": verified})
        elif cmd == "setExceptionBreakpoints":
            filters = args.get("filters", [])
            self.break_on_exceptions = bool(filters)
            self._send_response(req, True)
        elif cmd == "configurationDone":
            self._send_response(req, True)
            self._launch_script_thread()
        elif cmd == "threads":
            threads = [{"id": t.ident or 1, "name": t.name} for t in threading.enumerate()]
            self._send_response(req, True, {"threads": threads})
        elif cmd == "stackTrace":
            frames = []
            for idx, (frame, lineno) in enumerate(self._bdb.current_stack):
                frames.append(
                    {
                        "id": idx,
                        "name": frame.f_code.co_name,
                        "source": {"name": os.path.basename(frame.f_code.co_filename), "path": frame.f_code.co_filename},
                        "line": lineno,
                        "column": 1,
                    }
                )
            self._send_response(req, True, {"stackFrames": frames, "totalFrames": len(frames)})
        elif cmd == "scopes":
            frame_id = int(args.get("frameId", 0))
            frame = self._bdb.current_stack[frame_id][0] if frame_id < len(self._bdb.current_stack) else self._bdb.current_frame
            scopes = []
            if frame is not None:
                locals_ref = self._alloc_var_ref(("locals", frame))
                globals_ref = self._alloc_var_ref(("globals", frame))
                scopes.append({"name": "Locals", "variablesReference": locals_ref, "expensive": False})
                scopes.append({"name": "Globals", "variablesReference": globals_ref, "expensive": True})
            self._send_response(req, True, {"scopes": scopes})
        elif cmd == "variables":
            ref = int(args.get("variablesReference", 0))
            target = self._var_refs.get(ref)
            items = self._expand_variable_target(target)
            self._send_response(req, True, {"variables": items})
        elif cmd == "setVariable":
            ref = int(args.get("variablesReference", 0))
            name = str(args.get("name", ""))
            expr = str(args.get("value", ""))
            ok, val_repr, var_type, err = self._set_variable(ref, name, expr)
            if ok:
                self._send_response(req, True, {"value": val_repr, "type": var_type})
            else:
                self._send_response(req, False, message=err or "Failed to set variable")
        elif cmd == "evaluate":
            expr = str(args.get("expression", ""))
            frame_id = int(args.get("frameId", 0))
            frame = self._bdb.current_stack[frame_id][0] if frame_id < len(self._bdb.current_stack) else self._bdb.current_frame
            if frame is None:
                self._send_response(req, False, message="No active frame")
            else:
                try:
                    val = eval(expr, frame.f_globals, frame.f_locals)
                    vref = self._alloc_var_ref(("obj", val)) if self._is_expandable(val) else 0
                    self._send_response(req, True, {"result": repr(val), "type": type(val).__name__, "variablesReference": vref})
                except Exception as exc:
                    self._send_response(req, False, message=f"{type(exc).__name__}: {exc}")
        elif cmd == "continue":
            self._send_response(req, True, {"allThreadsContinued": True})
            self._bdb.resume("continue")
        elif cmd == "next":
            self._send_response(req, True)
            self._bdb.resume("next")
        elif cmd == "stepIn":
            self._send_response(req, True)
            self._bdb.resume("step_in")
        elif cmd == "stepOut":
            self._send_response(req, True)
            self._bdb.resume("step_out")
        elif cmd == "pause":
            self._bdb.request_pause()
            self._send_response(req, True)
        elif cmd == "disconnect":
            self._send_response(req, True)
            self._bdb.resume("quit")
            return False
        else:
            self._send_response(req, True, {})
        return True

    def _is_expandable(self, val: Any) -> bool:
        return isinstance(val, (dict, list, tuple, set)) or hasattr(val, "__dict__")

    def _make_var_item(self, name: str, val: Any) -> dict[str, Any]:
        vref = self._alloc_var_ref(("obj", val)) if self._is_expandable(val) else 0
        return {
            "name": str(name),
            "value": repr(val)[:300],
            "type": type(val).__name__,
            "memoryReference": hex(id(val)),
            "variablesReference": vref,
        }

    def _expand_variable_target(self, target: Any) -> list[dict[str, Any]]:
        if target is None:
            return []
        kind, obj = target
        if kind == "locals":
            return [self._make_var_item(k, v) for k, v in obj.f_locals.items() if not k.startswith("__")]
        if kind == "globals":
            return [self._make_var_item(k, v) for k, v in obj.f_globals.items() if not k.startswith("__")][:100]
        if kind == "obj":
            if isinstance(obj, dict):
                return [self._make_var_item(repr(k), v) for k, v in list(obj.items())[:100]]
            if isinstance(obj, (list, tuple)):
                return [self._make_var_item(f"[{i}]", v) for i, v in enumerate(obj[:100])]
            if isinstance(obj, set):
                return [self._make_var_item(f"{{{i}}}", v) for i, v in enumerate(list(obj)[:100])]
            if hasattr(obj, "__dict__"):
                return [self._make_var_item(k, v) for k, v in vars(obj).items()]
        return []

    def _set_variable(self, ref: int, name: str, expr: str) -> tuple[bool, str, str, Optional[str]]:
        target = self._var_refs.get(ref)
        frame = self._bdb.current_frame
        if target is None and frame is not None:
            # Fallback if a client passes frame id 0 or a stale ref: check active frame locals/globals
            if name in frame.f_locals:
                target = ("locals", frame)
            elif name in frame.f_globals:
                target = ("globals", frame)
        if target is None:
            return False, "", "", f"Unknown variablesReference ({ref})"
        kind, obj = target
        g = frame.f_globals if frame is not None else {}
        l = frame.f_locals if frame is not None else {}
        try:
            new_val = eval(expr, g, l)
        except Exception as exc:
            return False, "", "", f"Expression error: {exc}"

        try:
            if kind == "locals":
                obj.f_locals[name] = new_val
                try:
                    ctypes.pythonapi.PyFrame_LocalsToFast(ctypes.py_object(obj), ctypes.c_int(0))
                except Exception:
                    pass
            elif kind == "globals":
                obj.f_globals[name] = new_val
            elif kind == "obj":
                if isinstance(obj, dict):
                    key = eval(name, g, l) if name.startswith(("'", '"')) else name
                    obj[key] = new_val
                elif isinstance(obj, list):
                    idx = int(name.strip("[]"))
                    obj[idx] = new_val
                else:
                    setattr(obj, name, new_val)
            return True, repr(new_val), type(new_val).__name__, None
        except Exception as exc:
            return False, "", "", str(exc)
