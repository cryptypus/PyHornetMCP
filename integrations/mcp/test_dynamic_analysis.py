"""Unit and real-Python execution tests for integrations/mcp/dynamic_analysis.py."""

from __future__ import annotations

import json
import py_compile
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from dynamic_analysis import (
    READONLY_FORBIDDEN_PATTERNS,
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
    extract_json_line,
    parse_sentinel_json,
    run_dynamic_trace,
)

MCP_DIR = Path(__file__).resolve().parent


def _run_payload(setup: str, payload: str, *, strip_modules: tuple[str, ...] = ()) -> dict:
    blocker = ""
    if strip_modules:
        blocker = (
            "import sys\n"
            f"for _m in {strip_modules!r}:\n"
            "    sys.modules[_m] = None\n"
        )
    code = f"{setup}\n{blocker}\n{payload}\n"
    with tempfile.NamedTemporaryFile(mode="w", suffix=".py", encoding="utf-8", delete=False) as fh:
        fh.write(code)
        path = Path(fh.name)
    try:
        proc = subprocess.run(
            [sys.executable, str(path)],
            capture_output=True,
            text=True,
            encoding="utf-8",
        )
    finally:
        path.unlink(missing_ok=True)
    if proc.returncode != 0:
        raise AssertionError(f"Payload failed (exit {proc.returncode}):\n{proc.stderr}")
    return parse_sentinel_json(proc.stdout)


class TestStaticAndSafety(unittest.TestCase):
    def test_mcp_scripts_compile(self) -> None:
        for name in ("server.py", "dynamic_analysis.py", "test_stdio.py"):
            py_compile.compile(str(MCP_DIR / name), doraise=True)

    def test_server_tools_match_test_stdio(self) -> None:
        server_src = (MCP_DIR / "server.py").read_text(encoding="utf-8")
        defined = set(re.findall(r"@server\.tool\(\)\s*\n\s*def (\w+)\(", server_src))
        test_src = (MCP_DIR / "test_stdio.py").read_text(encoding="utf-8")
        expected = set(re.findall(r'"([a-z_]+)",', test_src.split("EXPECTED_TOOLS")[1].split("}")[0]))
        self.assertEqual(defined, expected, f"Mismatch: only_in_server={defined - expected}, only_in_test={expected - defined}")
        self.assertEqual(len(defined), 45)

    def test_readonly_payloads_avoid_mutating_patterns(self) -> None:
        readonly_payloads = {
            "snapshot": build_snapshot_payload(),
            "inspect_symbol": build_inspect_symbol_payload("__main__", "x"),
            "class_hierarchy": build_class_hierarchy_payload(),
            "threads": build_threads_payload(),
            "module_meta": build_module_meta_payload("__main__"),
            "memory_scan": build_memory_scan_payload("abc"),
            "sample_live": build_sample_live_payload(200, 20),
            "gc_analysis": build_gc_analysis_payload(15),
            "capabilities": build_capabilities_payload(),
            "bytecode_scan": build_bytecode_scan_payload(),
            "find_referrers": build_find_referrers_payload(source="__main__", name="x"),
            "watch_symbol": build_watch_symbol_payload("__main__", "x", duration_ms=150, interval_ms=30),
        }
        for label, code in readonly_payloads.items():
            for pat in READONLY_FORBIDDEN_PATTERNS:
                self.assertNotIn(pat, code, f"Read-only payload '{label}' contains forbidden pattern '{pat}'")


class TestRuntimeAndDynamicPayloads(unittest.TestCase):
    COMMON_SETUP = (
        "APP_NAME = 'HornetDemo'\n"
        "API_TOKEN = 'secret-123'\n"
        "COUNT = 10\n"
        "CONFIG = {'host': 'localhost', 'password': 'pw'}\n"
        "class Base:\n"
        "    def ping(self):\n"
        "        return 'pong'\n"
        "class Service(Base):\n"
        "    TAG = 'svc'\n"
        "    def __init__(self):\n"
        "        self.note = 'live-instance-note'\n"
        "    @classmethod\n"
        "    def make(cls):\n"
        "        return cls()\n"
        "    @staticmethod\n"
        "    def helper():\n"
        "        return 1\n"
        "    def fetch(self):\n"
        "        url = 'https://example.com/api'\n"
        "        return eval('1+1'), url\n"
        "svc = Service()\n"
    )

    def test_snapshot_symbol_classes_threads_meta(self) -> None:
        strip = ("json", "platform", "inspect", "os", "threading", "gc", "ast")
        for s in ((), strip):
            with self.subTest(strip=bool(s)):
                snap = _run_payload(self.COMMON_SETUP, build_snapshot_payload(), strip_modules=s)
                self.assertEqual(snap["modules"][0]["name"], "__main__")
                by_name = {x["name"]: x for x in snap["strings"]}
                self.assertEqual(by_name["APP_NAME"]["value"], "HornetDemo")
                self.assertEqual(by_name["API_TOKEN"]["value"], "[REDACTED]")
                self.assertEqual(by_name["note"]["value"], "live-instance-note")

                sym = _run_payload(self.COMMON_SETUP, build_inspect_symbol_payload("__main__", "CONFIG"), strip_modules=s)
                self.assertEqual(sym["type_name"], "dict")
                items = {i["key"]: i for i in sym["items"]}
                self.assertEqual(items["host"]["value"], "'localhost'")
                self.assertEqual(items["password"]["value"], "[REDACTED]")

                secret_sym = _run_payload(self.COMMON_SETUP, build_inspect_symbol_payload("__main__", "API_TOKEN"), strip_modules=s)
                self.assertTrue(secret_sym["is_redacted"])
                self.assertEqual(secret_sym["value_preview"], "[REDACTED]")

                hier = _run_payload(self.COMMON_SETUP, build_class_hierarchy_payload(), strip_modules=s)
                names = {c["name"]: c for c in hier["classes"]}
                self.assertIn("Service", names)
                self.assertIn("__main__.Service", names["Base"]["subclasses"])
                self.assertIn("make", names["Service"]["class_methods"])
                self.assertIn("helper", names["Service"]["static_methods"])

                thr = _run_payload(self.COMMON_SETUP, build_threads_payload(), strip_modules=s)
                self.assertGreaterEqual(thr["count"], 1)
                self.assertTrue(thr["threads"][0]["stack"])

                meta = _run_payload(self.COMMON_SETUP, build_module_meta_payload("__main__"), strip_modules=s)
                self.assertIn("Service", meta["classes"])

    def test_capabilities_bytecode_sample_watch(self) -> None:
        setup = self.COMMON_SETUP + "\nimport socket\nimport os\nos.environ['TEST_API_KEY'] = 'topsecret'\nos.environ['TEST_PUBLIC_FLAG'] = 'yes'\n"
        caps = _run_payload(setup, build_capabilities_payload())
        self.assertIn("network", caps["capabilities"])
        self.assertIn("socket", caps["capabilities"]["network"])
        self.assertEqual(caps["env"]["TEST_API_KEY"], "[REDACTED]")
        self.assertEqual(caps["env"]["TEST_PUBLIC_FLAG"], "yes")

        bc = _run_payload(self.COMMON_SETUP, build_bytecode_scan_payload(module_name="__main__"))
        hit = next(f for f in bc["findings"] if f["function"] == "Service.fetch")
        self.assertIn("eval", hit["interesting_names"])
        self.assertIn("https://example.com/api", hit["urls"])

        sample = _run_payload(self.COMMON_SETUP, build_sample_live_payload(duration_ms=150, interval_ms=25))
        self.assertGreaterEqual(sample["samples"], 1)
        self.assertIsNotNone(sample["object_count_delta"])

        watch_setup = (
            "import threading, time\n"
            "COUNTER = 0\n"
            "def _bump():\n"
            "    global COUNTER\n"
            "    for _ in range(3):\n"
            "        time.sleep(0.05)\n"
            "        COUNTER += 1\n"
            "t = threading.Thread(target=_bump, daemon=True)\n"
            "t.start()\n"
        )
        watch = _run_payload(watch_setup, build_watch_symbol_payload("__main__", "COUNTER", duration_ms=260, interval_ms=30))
        self.assertGreaterEqual(watch["changes"], 1)

    def test_gc_analysis_and_referrers(self) -> None:
        gc_rep = _run_payload(self.COMMON_SETUP, build_gc_analysis_payload(top_n=10))
        self.assertGreater(gc_rep["total_objects"], 0)
        self.assertTrue(any("Service" in t["type"] for t in gc_rep["top_user_types"]))

        ref_rep = _run_payload(self.COMMON_SETUP, build_find_referrers_payload(source="__main__", name="CONFIG"))
        self.assertEqual(ref_rep["target_type"], "dict")
        self.assertGreaterEqual(ref_rep["referrer_count"], 1)

    def test_set_value_and_memory_scan_patch(self) -> None:
        updated = _run_payload(self.COMMON_SETUP, build_set_value_payload("__main__", "COUNT", "99"))
        self.assertEqual(updated["value_preview"], "99")

        combined = (
            self.COMMON_SETUP
            + "\n"
            + build_memory_scan_payload("localhost", exact=True, value_type="str")
            + "\n_target = next(m for m in _matches_out if m['key'] == 'host')\n"
            + build_memory_patch_payload("0", "dict", "host", "str", "127.0.0.1").replace(
                "int('0')", "int(_target['owner_id'])"
            )
        )
        res = _run_payload("", combined)
        self.assertEqual(res["new_value"], "127.0.0.1")

    def test_diff_snapshots(self) -> None:
        before = {
            "modules": [{"name": "__main__"}, {"name": "sys"}],
            "globals": [{"name": "COUNT", "type_name": "int", "value_preview": "1"}],
            "classes": [],
            "functions": [],
            "strings": [{"source": "module:__main__", "name": "MSG", "value": "hi"}],
            "active_threads": 1,
        }
        after = {
            "modules": [{"name": "__main__"}, {"name": "sys"}, {"name": "json"}],
            "globals": [
                {"name": "COUNT", "type_name": "int", "value_preview": "2"},
                {"name": "EXTRA", "type_name": "str", "value_preview": "'ok'"},
            ],
            "classes": [{"module": "__main__", "name": "Foo"}],
            "functions": [],
            "strings": [{"source": "module:__main__", "name": "MSG", "value": "bye"}],
            "active_threads": 3,
        }
        d = diff_snapshots(before, after)
        self.assertEqual(d["modules_added"], ["json"])
        self.assertEqual(d["globals_changed"][0]["name"], "COUNT")
        self.assertEqual(d["globals_added"][0]["name"], "EXTRA")
        self.assertEqual(d["classes_added"], ["__main__.Foo"])
        self.assertEqual(d["strings_changed"][0]["after"], "bye")
        self.assertEqual(d["threads_delta"], 2)

        scan_diff = diff_snapshots(
            {"matches": [{"owner_id": "1", "key": "a", "value": "1"}]},
            {"matches": [{"owner_id": "1", "key": "a", "value": "2"}, {"owner_id": "2", "key": "b", "value": "3"}]},
        )
        self.assertEqual(scan_diff["counts"], {"added": 1, "removed": 0, "changed": 1})

    def test_dynamic_trace_script(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "target.py"
            script.write_text(
                "import os\n"
                "def leaf(x):\n"
                "    try:\n"
                "        return 1 / x\n"
                "    except ZeroDivisionError:\n"
                "        return -1\n"
                "def entry():\n"
                "    return leaf(2) + leaf(0)\n"
                "print('RESULT', entry())\n",
                encoding="utf-8",
            )
            rep = run_dynamic_trace(script, cwd=Path(tmp), timeout_secs=10.0)
            self.assertFalse(rep["timed_out"])
            self.assertEqual(rep["exit_code"], 0)
            self.assertIn("RESULT", rep["stdout"])
            frames = {c["frame"].split("@")[0]: c["count"] for c in rep["call_counts"]}
            self.assertEqual(frames["leaf"], 2)
            self.assertIn("entry -> leaf", {e["edge"] for e in rep["call_edges"]})
            self.assertTrue(any(ex["type"] == "ZeroDivisionError" for ex in rep["exceptions"]))

    def test_extract_json_line(self) -> None:
        self.assertEqual(extract_json_line('noise\n__PYHORNET_JSON__{"a": 1}\n'), '{"a": 1}')


if __name__ == "__main__":
    unittest.main()
