"""Automated unit & integration tests for pyhornet_agent."""

from __future__ import annotations

import json
import os
import socket
import tempfile
import threading
import unittest

from pyhornet_agent.attach_server import (
    ATTACH_PROTOCOL_VERSION,
    AttachServer,
    _recv_frame,
    _send_frame,
    execute_python_code,
)
from pyhornet_agent.dap_server import StdlibDapServer
from pyhornet_agent.events import EventCollector
from pyhornet_agent.profiler import RuntimeProfiler
from pyhornet_agent.protocol import IpcClient, redact_mapping


class _DapTestClient:
    def __init__(self, sock: socket.socket) -> None:
        self.sock = sock
        self._buf = b""

    def send(self, seq: int, cmd: str, args: dict | None = None) -> None:
        msg = {"seq": seq, "type": "request", "command": cmd, "arguments": args or {}}
        body = json.dumps(msg).encode("utf-8")
        self.sock.sendall(f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body)

    def recv(self) -> dict:
        while b"\r\n\r\n" not in self._buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise EOFError("DAP stream closed")
            self._buf += chunk
        sep = self._buf.index(b"\r\n\r\n")
        hdr = self._buf[:sep].decode("ascii")
        length = int([l for l in hdr.split("\r\n") if l.lower().startswith("content-length:")][0].split(":")[1])
        total = sep + 4 + length
        while len(self._buf) < total:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise EOFError("DAP stream closed")
            self._buf += chunk
        body = self._buf[sep + 4 : total]
        self._buf = self._buf[total:]
        return json.loads(body.decode("utf-8"))


class TestPyHornetAgent(unittest.TestCase):
    def test_secret_redaction(self) -> None:
        redacted = redact_mapping({
            "api_key": "sk-1234",
            "db_password": "pw",
            "session_cookie": "abc",
            "count": 5,
        })
        self.assertEqual(redacted["api_key"], "[REDACTED]")
        self.assertEqual(redacted["db_password"], "[REDACTED]")
        self.assertEqual(redacted["session_cookie"], "[REDACTED]")
        self.assertEqual(redacted["count"], 5)

    def test_ipc_client_context_manager(self) -> None:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as srv:
            srv.bind(("127.0.0.1", 0))
            srv.listen(1)
            port = srv.getsockname()[1]
            received: list[bytes] = []

            def accept_once() -> None:
                with srv.accept()[0] as conn:
                    received.append(conn.recv(4096))

            t = threading.Thread(target=accept_once, daemon=True)
            t.start()
            with IpcClient(port) as client:
                client.send("ping", {"ok": True})
            t.join(timeout=2.0)
            self.assertTrue(received and len(received[0]) > 4)
            length = int.from_bytes(received[0][:4], "little")
            body = json.loads(received[0][4 : 4 + length].decode("utf-8"))
            self.assertEqual(body["kind"], "ping")
            self.assertEqual(body["payload"], {"ok": True})

    def test_event_collector_levels(self) -> None:
        collector = EventCollector(level="detailed")
        collector.start()

        def helper(secret_token: str, value: int) -> int:
            return value * 2

        self.assertEqual(helper("top-secret", 21), 42)
        collector.stop()
        cats = {e["category"] for e in collector.events}
        self.assertIn("app_lifecycle", cats)
        self.assertIn("function_execution", cats)
        helper_events = [e for e in collector.events if e.get("function") == "helper"]
        self.assertTrue(helper_events)
        self.assertEqual(helper_events[0]["metadata"]["locals"]["secret_token"], "[REDACTED]")

    def test_profiler_generates_stats_and_flame_tree(self) -> None:
        def work() -> int:
            return sum(i * i for i in range(2000))

        profiler = RuntimeProfiler("memory_test.py", capture_memory=True)
        session = profiler.profile_callable(work, name="unit-profile")
        self.assertGreater(session["duration_ms"], 0.0)
        self.assertIsNotNone(session["flame_root"])
        self.assertTrue(len(session["functions"]) >= 1)

    def test_stdlib_dap_breakpoints_variables_and_modification(self) -> None:
        with tempfile.NamedTemporaryFile("w", suffix=".py", delete=False, encoding="utf-8") as fh:
            fh.write("x = 10\n")
            fh.write("y = x + 5\n")
            fh.write("z = y * 2\n")
            script_path = fh.name

        try:
            server = StdlibDapServer(script_path, port=0, stop_on_entry=False)
            t = threading.Thread(target=server.serve_once, daemon=True)
            t.start()

            sock = socket.create_connection(("127.0.0.1", server.bound_port), timeout=5.0)
            sock.settimeout(5.0)
            client = _DapTestClient(sock)
            client.send(1, "initialize")
            resp1 = client.recv()
            self.assertTrue(resp1["success"])
            ev_init = client.recv()
            self.assertEqual(ev_init["event"], "initialized")

            client.send(2, "setBreakpoints", {"source": {"path": script_path}, "breakpoints": [{"line": 2}]})
            bp_resp = client.recv()
            self.assertTrue(bp_resp["body"]["breakpoints"][0]["verified"])

            client.send(3, "configurationDone")
            client.recv()  # response
            stopped = client.recv()
            self.assertEqual(stopped["event"], "stopped")

            client.send(4, "stackTrace", {"threadId": stopped["body"]["threadId"]})
            st = client.recv()
            frame_id = st["body"]["stackFrames"][0]["id"]

            client.send(5, "scopes", {"frameId": frame_id})
            scopes = client.recv()
            locals_ref = scopes["body"]["scopes"][0]["variablesReference"]

            client.send(6, "setVariable", {"variablesReference": locals_ref, "name": "x", "value": "99"})
            sv = client.recv()
            self.assertTrue(sv["success"])
            self.assertEqual(sv["body"]["value"], "99")

            client.send(7, "evaluate", {"expression": "x + 1", "frameId": frame_id})
            ev_res = client.recv()
            self.assertEqual(ev_res["body"]["result"], "100")

            client.send(8, "continue")
            client.recv()
            term = client.recv()
            self.assertEqual(term["event"], "terminated")
            sock.close()
            t.join(timeout=3.0)
        finally:
            os.remove(script_path)

    def test_attach_server_auth_execute_exception_and_detach(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            os.environ["PYHORNET_ENDPOINTS_DIR"] = tmp
            try:
                server = AttachServer(script="unit_attach_target.py")
                server.start()
                try:
                    # Execute directly first
                    direct = execute_python_code("a = 7\nprint('ok')\na * 6", {"__name__": "__main__"})
                    self.assertTrue(direct["ok"])
                    self.assertEqual(direct["stdout"].strip(), "ok")
                    self.assertEqual(direct["return_value"], "42")

                    # Connect over loopback (no auth token required)
                    with socket.create_connection(("127.0.0.1", server.port), timeout=3.0) as bad:
                        _send_frame(bad, {
                            "id": "1",
                            "op": "hello",
                            "protocol_version": 999,
                        })
                        bad_resp = _recv_frame(bad)
                        self.assertFalse(bad_resp["ok"])

                    # Connect with valid protocol version -> execute + exception + detach
                    with socket.create_connection(("127.0.0.1", server.port), timeout=3.0) as sock:
                        _send_frame(sock, {
                            "id": "2",
                            "op": "hello",
                            "protocol_version": ATTACH_PROTOCOL_VERSION,
                        })
                        hello = _recv_frame(sock)
                        self.assertTrue(hello["ok"])

                        _send_frame(sock, {
                            "id": "3",
                            "op": "execute",
                            "execution_id": "e1",
                            "code": "print('hi')\n2 + 3",
                        })
                        res = _recv_frame(sock)
                        self.assertTrue(res["ok"])
                        self.assertEqual(res["stdout"].strip(), "hi")
                        self.assertEqual(res["return_value"], "5")

                        _send_frame(sock, {
                            "id": "4",
                            "op": "execute",
                            "execution_id": "e2",
                            "code": "1 / 0",
                        })
                        err = _recv_frame(sock)
                        self.assertFalse(err["ok"])
                        self.assertEqual(err["exception_type"], "ZeroDivisionError")

                        _send_frame(sock, {"id": "5", "op": "detach"})
                        det = _recv_frame(sock)
                        self.assertTrue(det["ok"])
                finally:
                    server.stop()
            finally:
                os.environ.pop("PYHORNET_ENDPOINTS_DIR", None)


if __name__ == "__main__":
    unittest.main()
