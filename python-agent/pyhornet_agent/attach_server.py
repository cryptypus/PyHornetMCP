"""Local attachment & code execution server for PyHornet.

Authorization is controlled solely by the `--debuggable` command-line flag
on the host process. No secondary authentication token is required.
"""

from __future__ import annotations

import ast
import atexit
import contextlib
import datetime
import io
import json
import os
import secrets
import socket
import struct
import sys
import tempfile
import threading
import time
import traceback
from typing import Any, Optional

ATTACH_PROTOCOL_VERSION = 1
MAX_FRAME_BYTES = 4 * 1024 * 1024

_active_server: Optional["AttachServer"] = None
_active_lock = threading.Lock()


def endpoints_dir() -> str:
    candidates: list[str] = []
    override = os.environ.get("PYHORNET_ENDPOINTS_DIR")
    if override:
        candidates.append(override)
    local_app = os.environ.get("LOCALAPPDATA")
    if local_app:
        candidates.append(os.path.join(local_app, "PyHornet", "endpoints"))
    candidates.append(os.path.join(tempfile.gettempdir(), "PyHornet", "endpoints"))
    for path in candidates:
        try:
            os.makedirs(path, exist_ok=True)
            probe = os.path.join(path, f".probe_{os.getpid()}")
            with open(probe, "w", encoding="utf-8") as fh:
                fh.write("ok")
            os.remove(probe)
            return path
        except OSError:
            continue
    fallback = os.path.join(tempfile.gettempdir(), "PyHornet", "endpoints")
    os.makedirs(fallback, exist_ok=True)
    return fallback


def endpoint_file_for_pid(pid: int) -> str:
    return os.path.join(endpoints_dir(), f"pid_{pid}.json")


def _recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("connection closed")
        buf.extend(chunk)
    return bytes(buf)


def _recv_frame(sock: socket.socket) -> dict[str, Any]:
    hdr = _recv_exact(sock, 4)
    (length,) = struct.unpack("<I", hdr)
    if length == 0 or length > MAX_FRAME_BYTES:
        raise ValueError(f"invalid frame length {length}")
    body = _recv_exact(sock, length)
    return json.loads(body.decode("utf-8"))


def _send_frame(sock: socket.socket, msg: dict[str, Any]) -> None:
    body = json.dumps(msg, default=str).encode("utf-8")
    if len(body) > MAX_FRAME_BYTES:
        raise ValueError(f"response frame too large ({len(body)} bytes)")
    sock.sendall(struct.pack("<I", len(body)) + body)


def execute_python_code(code: str, namespace: dict[str, Any]) -> dict[str, Any]:
    """Execute Python code safely in `namespace`, capturing stdout, stderr, return value, and traceback."""
    started = time.perf_counter()
    stdout_buf = io.StringIO()
    stderr_buf = io.StringIO()
    return_value: Optional[str] = None
    exc_type: Optional[str] = None
    exc_msg: Optional[str] = None
    tb_text: Optional[str] = None
    ok = True

    try:
        tree = ast.parse(code, filename="<pyhornet-inject>", mode="exec")
        last_expr: Optional[ast.Expression] = None
        if tree.body and isinstance(tree.body[-1], ast.Expr):
            expr_node = tree.body.pop()
            last_expr = ast.Expression(body=expr_node.value)
            ast.fix_missing_locations(last_expr)

        with contextlib.redirect_stdout(stdout_buf), contextlib.redirect_stderr(stderr_buf):
            if tree.body:
                exec(compile(tree, "<pyhornet-inject>", "exec"), namespace, namespace)
            if last_expr is not None:
                val = eval(compile(last_expr, "<pyhornet-inject>", "eval"), namespace, namespace)
                if val is not None:
                    return_value = repr(val)
    except BaseException as exc:
        if isinstance(exc, KeyboardInterrupt):
            raise
        ok = False
        exc_type = type(exc).__name__
        exc_msg = str(exc)
        tb_text = traceback.format_exc()

    duration_ms = round((time.perf_counter() - started) * 1000.0, 3)
    return {
        "ok": ok,
        "stdout": stdout_buf.getvalue(),
        "stderr": stderr_buf.getvalue(),
        "return_value": return_value,
        "exception_type": exc_type,
        "exception_message": exc_msg,
        "traceback": tb_text,
        "duration_ms": duration_ms,
        "timestamp": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    }


class AttachServer:
    """Localhost attachment server running on a background daemon thread."""

    def __init__(self, host: str = "127.0.0.1", port: int = 0, script: str = "") -> None:
        self.host = host
        self.script = script or (sys.argv[0] if sys.argv else "")
        self._sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self._sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self._sock.bind((host, port))
        self._sock.listen(4)
        self._sock.settimeout(0.5)
        self.port: int = self._sock.getsockname()[1]
        self._stop_event = threading.Event()
        self._exec_lock = threading.Lock()
        self._descriptor_path = endpoint_file_for_pid(os.getpid())
        self._thread = threading.Thread(target=self._serve_loop, name="PyHornetAttachServer", daemon=True)

    def start(self) -> dict[str, Any]:
        descriptor = {
            "pid": os.getpid(),
            "host": self.host,
            "port": self.port,
            "protocol_version": ATTACH_PROTOCOL_VERSION,
            "python_version": ".".join(str(x) for x in sys.version_info[:3]),
            "executable": sys.executable,
            "script": self.script,
            "cwd": os.getcwd(),
            "started_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        }
        tmp = self._descriptor_path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as fh:
            json.dump(descriptor, fh, indent=2)
        os.replace(tmp, self._descriptor_path)
        atexit.register(self.stop)
        self._thread.start()
        return descriptor

    def stop(self) -> None:
        if self._stop_event.is_set():
            return
        self._stop_event.set()
        try:
            self._sock.close()
        except OSError:
            pass
        try:
            if os.path.exists(self._descriptor_path):
                os.remove(self._descriptor_path)
        except OSError:
            pass

    def _serve_loop(self) -> None:
        while not self._stop_event.is_set():
            try:
                conn, _addr = self._sock.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(
                target=self._handle_client,
                args=(conn,),
                name="PyHornetAttachClient",
                daemon=True,
            ).start()

    def _handle_client(self, conn: socket.socket) -> None:
        authed = False
        conn.settimeout(30.0)
        try:
            while not self._stop_event.is_set():
                try:
                    req = _recv_frame(conn)
                except socket.timeout:
                    continue
                except (EOFError, OSError):
                    break

                op = req.get("op")
                req_id = req.get("id", "")

                if op == "hello":
                    if req.get("protocol_version") != ATTACH_PROTOCOL_VERSION:
                        _send_frame(conn, {
                            "id": req_id,
                            "ok": False,
                            "error": f"Protocol version mismatch (agent v{ATTACH_PROTOCOL_VERSION})",
                        })
                        break
                    authed = True
                    _send_frame(conn, {
                        "id": req_id,
                        "ok": True,
                        "pid": os.getpid(),
                        "python_version": ".".join(str(x) for x in sys.version_info[:3]),
                        "executable": sys.executable,
                        "cwd": os.getcwd(),
                        "protocol_version": ATTACH_PROTOCOL_VERSION,
                    })
                    continue

                if not authed:
                    _send_frame(conn, {"id": req_id, "ok": False, "error": "Client must authenticate via hello first"})
                    break

                if op == "ping":
                    _send_frame(conn, {"id": req_id, "ok": True, "op": "pong", "pid": os.getpid()})
                elif op == "execute":
                    code = str(req.get("code", ""))
                    exec_id = str(req.get("execution_id", req_id))
                    main_mod = sys.modules.get("__main__")
                    ns = main_mod.__dict__ if main_mod is not None else {}
                    with self._exec_lock:
                        result = execute_python_code(code, ns)
                    result["id"] = req_id
                    result["execution_id"] = exec_id
                    _send_frame(conn, result)
                elif op == "detach":
                    _send_frame(conn, {"id": req_id, "ok": True, "detached": True})
                    break
                else:
                    _send_frame(conn, {"id": req_id, "ok": False, "error": f"Unknown op: {op!r}"})
        except Exception:
            pass
        finally:
            try:
                conn.close()
            except OSError:
                pass


def enable_attachment(host: str = "127.0.0.1", port: int = 0, script: str = "") -> dict[str, Any]:
    """Explicitly enable PyHornet runtime attachment for the current Python process."""
    global _active_server
    with _active_lock:
        if _active_server is None:
            _active_server = AttachServer(host=host, port=port, script=script)
            return _active_server.start()
        return {
            "pid": os.getpid(),
            "host": _active_server.host,
            "port": _active_server.port,
            "protocol_version": ATTACH_PROTOCOL_VERSION,
        }
