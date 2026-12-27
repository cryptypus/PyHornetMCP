"""Zero-dependency runtime inspection, memory scan/patch, and dynamic analysis helpers.

All payloads executed inside a live target PID import only `sys` unconditionally
so stripped or frozen Python runtimes missing `platform`, `json`, `inspect`, `os`,
`threading`, `gc`, `ast`, or `re` still return structured `__PYHORNET_JSON__` results.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path
from typing import Any, Iterator, Mapping, Sequence

JSON_SENTINEL = "__PYHORNET_JSON__"

SENSITIVE_TOKENS = (
    "secret",
    "password",
    "passwd",
    "token",
    "api_key",
    "apikey",
    "private_key",
    "auth",
    "credential",
    "cookie",
    "dsn",
    "bearer",
    "session_id",
    "jwt",
)

# Exact patterns checked by PyHornet's `code_may_modify_state` heuristic.
READONLY_FORBIDDEN_PATTERNS = (
    "sys.exit(",
    "os._exit(",
    "os.remove(",
    "os.unlink(",
    "shutil.rmtree(",
    "setattr(",
    "delattr(",
    "os.environ[",
    "subprocess.",
    "open(",
    "globals()[",
)

_JSTR_HELPERS = r'''
_SENSITIVE = (
    "secret", "password", "passwd", "token", "api_key", "apikey",
    "private_key", "auth", "credential", "cookie", "dsn", "bearer",
    "session_id", "jwt",
)
def _is_sensitive(name):
    low = str(name).lower()
    for tok in _SENSITIVE:
        if tok in low:
            return True
    return False

def _jstr(s):
    out = ['"']
    for ch in str(s):
        c = ord(ch)
        if ch == '"': out.append('\\"')
        elif ch == '\\': out.append('\\\\')
        elif ch == '\b': out.append('\\b')
        elif ch == '\f': out.append('\\f')
        elif ch == '\n': out.append('\\n')
        elif ch == '\r': out.append('\\r')
        elif ch == '\t': out.append('\\t')
        elif c < 32 or c > 126: out.append('\\u%04x' % c)
        else: out.append(ch)
    out.append('"')
    return "".join(out)

def _jval(v):
    if v is None: return "null"
    if isinstance(v, bool): return "true" if v else "false"
    if isinstance(v, (int, float)):
        if v != v or v == float("inf") or v == float("-inf"):
            return _jstr(str(v))
        return str(v)
    if isinstance(v, str): return _jstr(v)
    if isinstance(v, (list, tuple)): return "[" + ",".join(_jval(x) for x in v) + "]"
    if isinstance(v, dict): return "{" + ",".join(_jstr(k) + ":" + _jval(val) for k, val in v.items()) + "}"
    return _jstr(str(v))

def _emit_json(obj):
    if _json is not None:
        try:
            text = _json.dumps(obj)
        except Exception:
            text = _jval(obj)
    else:
        text = _jval(obj)
    print("\n__PYHORNET_JSON__" + text)

def _is_user_module(name, mod_file):
    if name == "__main__":
        return True
    if not mod_file:
        return False
    low = str(mod_file).replace("/", "\\").lower()
    if "\\lib\\" in low or "\\site-packages\\" in low or ("\\python3" in low and "\\dlls\\" in low):
        return False
    return True
'''

_RUNTIME_HEADER = (
    "import sys\n"
    "try:\n    import json as _json\nexcept Exception:\n    _json = None\n"
    + _JSTR_HELPERS
)


def extract_json_line(stdout: str) -> str:
    """Return the JSON payload emitted after `__PYHORNET_JSON__`, ignoring target stdout noise."""
    for line in reversed(stdout.splitlines()):
        idx = line.find(JSON_SENTINEL)
        if idx != -1:
            return line[idx + len(JSON_SENTINEL) :].strip()
    return stdout.strip()


def parse_sentinel_json(stdout: str) -> dict[str, Any]:
    """Extract and parse a JSON dict from sentinel-prefixed remote execution stdout."""
    raw = extract_json_line(stdout)
    parsed = json.loads(raw)
    if not isinstance(parsed, dict):
        raise ValueError(f"Expected JSON object, got {type(parsed).__name__}")
    return parsed


@contextmanager
def temp_python_file(code: str, prefix: str = "pyhornet_mcp_") -> Iterator[Path]:
    """Write a Python script to a temporary file and remove it afterward."""
    fd, raw_path = tempfile.mkstemp(prefix=prefix, suffix=".py")
    path = Path(raw_path)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(code)
        yield path
    finally:
        path.unlink(missing_ok=True)


def is_sensitive_name(name: str) -> bool:
    low = name.lower()
    return any(tok in low for tok in SENSITIVE_TOKENS)


# ---------------------------------------------------------------------------
# 1. Runtime Inspector payloads
# ---------------------------------------------------------------------------

def build_snapshot_payload() -> str:
    """Build a read-only Runtime Inspector snapshot payload."""
    return (
        _RUNTIME_HEADER
        + r'''
try:
    import os as _os
except Exception:
    _os = None
try:
    import threading as _threading
except Exception:
    _threading = None
try:
    import inspect as _inspect
except Exception:
    _inspect = None
try:
    import gc as _gc
except Exception:
    _gc = None

def _is_class(obj):
    return isinstance(obj, type)

def _is_function(obj):
    return callable(obj) and hasattr(obj, "__code__") and not isinstance(obj, type)

def _safe_file_line(obj, fallback_file):
    co = getattr(obj, "__code__", None)
    if co is not None:
        return (getattr(co, "co_filename", None) or fallback_file), getattr(co, "co_firstlineno", None)
    if isinstance(obj, type):
        d = obj.__dict__
        m = d.get("__init__")
        mco = getattr(m, "__code__", None)
        if mco is not None:
            return (getattr(mco, "co_filename", None) or fallback_file), max(1, getattr(mco, "co_firstlineno", 1) - 1)
        for m in d.values():
            mco = getattr(m, "__code__", None)
            if mco is not None:
                return (getattr(mco, "co_filename", None) or fallback_file), max(1, getattr(mco, "co_firstlineno", 1) - 1)
    return fallback_file, None

def _fast_sig(name, fn):
    if _inspect is not None:
        try:
            return str(name) + str(_inspect.signature(fn))
        except Exception:
            pass
    co = getattr(fn, "__code__", None)
    if co is not None:
        argc = getattr(co, "co_argcount", 0)
        args = getattr(co, "co_varnames", ())[:argc]
        return str(name) + "(" + ", ".join(args) + ")"
    return str(name) + "(...)"

modules_out = []
classes_out = []
functions_out = []
globals_out = []
strings_out = []
_seen_str_owners = set()
_MAX_STRINGS = 1200

def _add_string(owner, location, source, key_name, val, editable=True):
    if len(strings_out) >= _MAX_STRINGS or not isinstance(val, str):
        return
    sk = str(key_name)
    redacted = _is_sensitive(sk)
    strings_out.append({
        "owner_id": str(id(owner)),
        "location": location,
        "source": source,
        "name": sk[:120],
        "value": "[REDACTED]" if redacted else val[:300],
        "length": 0 if redacted else len(val),
        "is_redacted": bool(redacted),
        "editable": bool(editable and not redacted),
    })

def _walk_value_strings(val, source, label, depth=0):
    if depth > 3 or len(strings_out) >= _MAX_STRINGS:
        return
    oid = id(val)
    if isinstance(val, dict):
        if oid in _seen_str_owners or len(val) > 300:
            return
        _seen_str_owners.add(oid)
        for k, v in list(val.items()):
            if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                continue
            if isinstance(v, str):
                _add_string(val, "dict", source + "." + label, k, v, True)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(k) + "]", depth + 1)
    elif isinstance(val, list):
        if oid in _seen_str_owners or len(val) > 200:
            return
        _seen_str_owners.add(oid)
        for idx, v in enumerate(val):
            if isinstance(v, str):
                _add_string(val, "list", source + "." + label, str(idx), v, True)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(idx) + "]", depth + 1)
    elif isinstance(val, tuple):
        if oid in _seen_str_owners or len(val) > 100:
            return
        _seen_str_owners.add(oid)
        for idx, v in enumerate(val):
            if isinstance(v, str):
                _add_string(val, "tuple", source + "." + label, str(idx), v, False)
            elif isinstance(v, (dict, list, tuple)):
                _walk_value_strings(v, source, label + "[" + str(idx) + "]", depth + 1)
    elif hasattr(val, "__dict__") and not _is_function(val) and not _is_class(val) and not hasattr(val, "__path__"):
        if oid in _seen_str_owners:
            return
        _seen_str_owners.add(oid)
        d = getattr(val, "__dict__", None)
        if isinstance(d, dict):
            cls_label = "instance:" + type(val).__name__ + "@" + hex(oid)
            for ak, av in list(d.items()):
                if isinstance(av, str):
                    _add_string(val, "instance", cls_label, ak, av, True)
                elif isinstance(av, (dict, list, tuple)):
                    _walk_value_strings(av, cls_label, str(ak), depth + 1)

all_names = list(sys.modules.keys())
all_names.sort()
if "__main__" in sys.modules:
    all_names = ["__main__"] + [n for n in all_names if n != "__main__"]

for name in all_names[:400]:
    mod = sys.modules.get(name)
    if mod is None:
        continue
    mod_file = getattr(mod, "__file__", None)
    mod_dict = getattr(mod, "__dict__", None)
    is_user = _is_user_module(name, mod_file)
    modules_out.append({
        "name": name,
        "file": str(mod_file) if mod_file else None,
        "is_builtin": mod_file is None,
        "is_package": hasattr(mod, "__path__"),
        "attr_count": len(mod_dict) if isinstance(mod_dict, dict) else 0,
        "is_user": bool(is_user),
    })
    if not is_user or not isinstance(mod_dict, dict):
        continue
    for attr_name, val in list(mod_dict.items()):
        if attr_name.startswith("__") and attr_name.endswith("__"):
            continue
        if name == "__main__" and len(globals_out) < 250:
            redacted = _is_sensitive(attr_name)
            try:
                preview = "[REDACTED]" if redacted else repr(val)[:220]
            except Exception:
                preview = "<unrepresentable>"
            expandable = (not redacted) and (
                isinstance(val, (dict, list, tuple, set))
                or (hasattr(val, "__dict__") and not _is_function(val) and not hasattr(val, "__path__"))
            )
            globals_out.append({
                "name": str(attr_name),
                "type_name": "bool" if isinstance(val, bool) else type(val).__name__,
                "value_preview": preview,
                "is_expandable": bool(expandable),
                "is_redacted": bool(redacted),
                "source": "__main__",
            })
        if isinstance(val, str):
            _add_string(mod, "module", "module:" + str(name), attr_name, val, True)
        elif isinstance(val, (dict, list, tuple)):
            _walk_value_strings(val, "module:" + str(name), str(attr_name), 0)
        elif hasattr(val, "__dict__") and not _is_class(val) and not _is_function(val) and not hasattr(val, "__path__"):
            _walk_value_strings(val, "module:" + str(name), str(attr_name), 0)
        if _is_class(val) and getattr(val, "__module__", None) == name and len(classes_out) < 180:
            methods, class_methods, static_methods, attrs = [], [], [], []
            for mname, mobj in val.__dict__.items():
                if mname.startswith("__") and mname.endswith("__") and mname != "__init__":
                    continue
                if isinstance(mobj, staticmethod):
                    static_methods.append(mname)
                elif isinstance(mobj, classmethod):
                    class_methods.append(mname)
                elif _is_function(mobj):
                    methods.append(mname)
                else:
                    attrs.append(mname)
                    if isinstance(mobj, str):
                        _add_string(val, "class", "class:" + str(name) + "." + str(attr_name), mname, mobj, True)
                    elif isinstance(mobj, (dict, list, tuple)):
                        _walk_value_strings(mobj, "class:" + str(name) + "." + str(attr_name), str(mname), 0)
            cfile, cline = _safe_file_line(val, str(mod_file) if mod_file else None)
            classes_out.append({
                "name": attr_name,
                "module": name,
                "bases": [b.__name__ for b in getattr(val, "__bases__", ())],
                "file": cfile,
                "line": cline,
                "methods": methods[:60],
                "class_methods": class_methods[:40],
                "static_methods": static_methods[:40],
                "attributes": attrs[:60],
            })
        elif _is_function(val) and getattr(val, "__module__", None) == name and len(functions_out) < 250:
            ffile, fline = _safe_file_line(val, str(mod_file) if mod_file else None)
            ann = []
            raw_ann = getattr(val, "__annotations__", None)
            if isinstance(raw_ann, dict):
                for ak, av in list(raw_ann.items())[:20]:
                    ann.append(str(ak) + ": " + str(getattr(av, "__name__", av)))
            functions_out.append({
                "name": attr_name,
                "module": name,
                "file": ffile,
                "line": fline,
                "signature": _fast_sig(attr_name, val),
                "annotations": ann,
            })

if _gc is not None and len(strings_out) < _MAX_STRINGS:
    try:
        for _obj in _gc.get_objects():
            if len(strings_out) >= _MAX_STRINGS:
                break
            if id(_obj) in _seen_str_owners:
                continue
            _ot = type(_obj)
            if _ot in (dict, list, tuple, set, str, int, float, bool, type) or callable(_obj):
                continue
            _om = getattr(_ot, "__module__", "") or ""
            if not _om or _om in ("builtins", "sys", "os", "io", "re", "json", "logging", "typing", "importlib", "threading", "tkinter", "collections", "functools", "pathlib"):
                continue
            _od = getattr(_obj, "__dict__", None)
            if isinstance(_od, dict):
                _seen_str_owners.add(id(_obj))
                _inst_src = "instance:" + _ot.__name__ + "@" + hex(id(_obj))
                for _ak, _av in list(_od.items()):
                    if isinstance(_av, str):
                        _add_string(_obj, "instance", _inst_src, _ak, _av, True)
                    elif isinstance(_av, (dict, list, tuple)):
                        _walk_value_strings(_av, _inst_src, str(_ak), 1)
    except Exception:
        pass

modules_out.sort(key=lambda m: (0 if m["name"] == "__main__" else (1 if m["is_user"] else 2), m["name"].lower()))

try:
    py_ver = sys.version.split()[0]
except Exception:
    py_ver = "unknown"
try:
    cwd_val = _os.getcwd() if _os is not None else ""
except Exception:
    cwd_val = ""
try:
    thr_count = _threading.active_count() if _threading is not None else len(sys._current_frames())
except Exception:
    thr_count = 1

_emit_json({
    "python_version": py_ver,
    "executable": str(getattr(sys, "executable", "")),
    "cwd": str(cwd_val),
    "active_threads": thr_count,
    "modules_total": len(all_names),
    "modules": modules_out,
    "classes": classes_out,
    "functions": functions_out,
    "globals": globals_out,
    "strings": strings_out,
})
'''
    )


def build_set_value_payload(source: str, name: str, value_literal: str) -> str:
    """Build a mutating payload that safely updates a literal value in a module/class namespace."""
    return (
        _RUNTIME_HEADER
        + f"_src = {source!r}\n_name = {name!r}\n_raw = {value_literal!r}\n"
        + r'''
try:
    import ast as _ast
except Exception:
    _ast = None

def _parse_literal(text):
    if _ast is not None:
        return _ast.literal_eval(text)
    t = text.strip()
    if t == "None": return None
    if t == "True": return True
    if t == "False": return False
    if len(t) >= 2 and ((t[0] == '"' and t[-1] == '"') or (t[0] == "'" and t[-1] == "'")):
        return t[1:-1]
    try:
        return int(t)
    except ValueError:
        return float(t)

_val = _parse_literal(_raw)
if _src == "__main__":
    _mod = sys.modules.get("__main__")
    if _mod is None:
        raise RuntimeError("__main__ module not found")
    _mod.__dict__[_name] = _val
elif _src.startswith("module:"):
    _mname = _src[7:]
    _mod = sys.modules.get(_mname)
    if _mod is None:
        raise RuntimeError("module not loaded: " + _mname)
    _mod.__dict__[_name] = _val
elif _src.startswith("class:"):
    _full = _src[6:]
    if "." not in _full:
        raise RuntimeError("invalid class source: " + _src)
    _mname, _cname = _full.rsplit(".", 1)
    _mod = sys.modules.get(_mname)
    if _mod is None or _cname not in _mod.__dict__:
        raise RuntimeError("class not found: " + _full)
    setattr(_mod.__dict__[_cname], _name, _val)
else:
    raise RuntimeError("unsupported source: " + _src)

_emit_json({
    "name": _name,
    "source": _src,
    "type_name": "bool" if isinstance(_val, bool) else type(_val).__name__,
    "value_preview": repr(_val)[:220],
    "string_value": _val[:300] if isinstance(_val, str) else None,
})
'''
    )


def build_inspect_symbol_payload(source: str, name: str, max_items: int = 60) -> str:
    """Safely traverse a dot-separated symbol path without `eval()` and redact sensitive entries."""
    return (
        _RUNTIME_HEADER
        + f"_src = {source!r}\n_name = {name!r}\n_max = {max(1, min(int(max_items), 300))!r}\n"
        + r'''
def _resolve_root(src):
    if src == "__main__":
        return sys.modules.get("__main__")
    if src.startswith("module:"):
        return sys.modules.get(src[7:])
    if src.startswith("class:"):
        full = src[6:]
        if "." not in full:
            return None
        mname, cname = full.rsplit(".", 1)
        m = sys.modules.get(mname)
        return m.__dict__.get(cname) if m is not None else None
    return sys.modules.get(src)

_root = _resolve_root(_src)
if _root is None:
    raise RuntimeError("source not found: " + _src)

_parts = [p for p in _name.split(".") if p]
_obj = _root
for _idx, _part in enumerate(_parts):
    if _part.startswith("__") and _part.endswith("__") and _part not in ("__init__", "__dict__"):
        raise RuntimeError("dunder access blocked: " + _part)
    if isinstance(_obj, dict) and _part in _obj:
        _obj = _obj[_part]
    elif hasattr(_obj, _part):
        _obj = getattr(_obj, _part)
    else:
        raise RuntimeError("symbol not found at '" + _part + "' in " + _name)

_redacted = _is_sensitive(_parts[-1] if _parts else _name)
_tname = "bool" if isinstance(_obj, bool) else type(_obj).__name__
_mro = [c.__name__ for c in getattr(_obj, "__mro__", ())] if isinstance(_obj, type) else [c.__name__ for c in type(_obj).__mro__[:8]]
_size = None
try:
    _size = sys.getsizeof(_obj)
except Exception:
    pass
_length = None
if isinstance(_obj, (str, bytes, list, tuple, dict, set, frozenset)):
    _length = len(_obj)

_preview = "[REDACTED]" if _redacted else repr(_obj)[:500]
_items = []
_attrs = []
if not _redacted:
    if isinstance(_obj, dict):
        for k, v in list(_obj.items())[:_max]:
            sk = str(k)
            r = _is_sensitive(sk)
            _items.append({
                "key": sk[:120],
                "type_name": "bool" if isinstance(v, bool) else type(v).__name__,
                "value": "[REDACTED]" if r else repr(v)[:200],
                "is_redacted": bool(r),
            })
    elif isinstance(_obj, (list, tuple, set, frozenset)):
        for i, v in enumerate(list(_obj)[:_max]):
            _items.append({
                "key": str(i),
                "type_name": "bool" if isinstance(v, bool) else type(v).__name__,
                "value": repr(v)[:200],
                "is_redacted": False,
            })
    _d = getattr(_obj, "__dict__", None)
    if isinstance(_d, dict):
        for ak, av in list(_d.items())[:_max]:
            if ak.startswith("__") and ak.endswith("__") and ak != "__init__":
                continue
            r = _is_sensitive(ak)
            _attrs.append({
                "name": str(ak)[:120],
                "type_name": "bool" if isinstance(av, bool) else type(av).__name__,
                "value": "[REDACTED]" if r else repr(av)[:200],
                "is_redacted": bool(r),
            })

_co = getattr(_obj, "__code__", None)
_loc = None
if _co is not None:
    _loc = {"file": getattr(_co, "co_filename", None), "line": getattr(_co, "co_firstlineno", None)}

_emit_json({
    "source": _src,
    "name": _name,
    "object_id": str(id(_obj)),
    "type_name": _tname,
    "module": getattr(_obj, "__module__", None) or getattr(type(_obj), "__module__", None),
    "mro": _mro,
    "size_bytes": _size,
    "length": _length,
    "is_redacted": bool(_redacted),
    "value_preview": _preview,
    "location": _loc,
    "items": _items,
    "attributes": _attrs,
})
'''
    )


def build_class_hierarchy_payload(module_filter: str | None = None) -> str:
    """List loaded user classes with inheritance hierarchy, MRO, subclasses, and method counts."""
    return (
        _RUNTIME_HEADER
        + f"_filter = {module_filter!r}\n"
        + r'''
_classes = []
_by_key = {}
for mname in list(sys.modules.keys()):
    if _filter and _filter.lower() not in mname.lower():
        continue
    mod = sys.modules.get(mname)
    if mod is None:
        continue
    mf = getattr(mod, "__file__", None)
    if not _filter and not _is_user_module(mname, mf):
        continue
    md = getattr(mod, "__dict__", None)
    if not isinstance(md, dict):
        continue
    for aname, obj in list(md.items()):
        if not isinstance(obj, type):
            continue
        if getattr(obj, "__module__", None) != mname:
            continue
        if len(_classes) >= 250:
            break
        d = obj.__dict__
        methods = []
        classmethods = []
        staticmethods = []
        for k, v in d.items():
            if k.startswith("__") and k.endswith("__") and k != "__init__":
                continue
            if isinstance(v, classmethod):
                classmethods.append(k)
            elif isinstance(v, staticmethod):
                staticmethods.append(k)
            elif callable(v) and hasattr(v, "__code__"):
                methods.append(k)
        cfile = str(mf) if mf else None
        cline = None
        init_obj = d.get("__init__")
        mco = getattr(init_obj, "__code__", None)
        if mco is not None:
            cfile = getattr(mco, "co_filename", None) or cfile
            cline = max(1, getattr(mco, "co_firstlineno", 1) - 1)
        subs = []
        try:
            subs = [s.__module__ + "." + s.__name__ for s in obj.__subclasses__()[:20]]
        except Exception:
            pass
        _classes.append({
            "name": aname,
            "module": mname,
            "qualname": getattr(obj, "__qualname__", aname),
            "bases": [b.__module__ + "." + b.__name__ for b in getattr(obj, "__bases__", ())],
            "mro": [c.__name__ for c in getattr(obj, "__mro__", ())],
            "subclasses": subs,
            "methods": methods[:60],
            "class_methods": classmethods[:30],
            "static_methods": staticmethods[:30],
            "file": cfile,
            "line": cline,
        })

_classes.sort(key=lambda c: (0 if c["module"] == "__main__" else 1, c["module"].lower(), c["name"].lower()))
_emit_json({"classes": _classes, "count": len(_classes)})
'''
    )


def build_threads_payload() -> str:
    """Capture active Python threads and their current stack traces via `sys._current_frames()`."""
    return (
        _RUNTIME_HEADER
        + r'''
try:
    import threading as _threading
except Exception:
    _threading = None

_frames = sys._current_frames()
_thread_meta = {}
if _threading is not None:
    try:
        for t in _threading.enumerate():
            if t.ident is not None:
                _thread_meta[t.ident] = {
                    "name": t.name,
                    "daemon": bool(t.daemon),
                    "alive": bool(t.is_alive()),
                }
    except Exception:
        pass

_out = []
for tid, frame in list(_frames.items()):
    stack = []
    cur = frame
    depth = 0
    while cur is not None and depth < 40:
        co = cur.f_code
        stack.append({
            "function": co.co_name,
            "file": co.co_filename,
            "line": cur.f_lineno,
        })
        cur = cur.f_back
        depth += 1
    meta = _thread_meta.get(tid, {"name": "thread-" + str(tid), "daemon": False, "alive": True})
    _out.append({
        "ident": int(tid),
        "name": meta["name"],
        "daemon": meta["daemon"],
        "alive": meta["alive"],
        "stack": stack,
    })

_emit_json({"threads": _out, "count": len(_out)})
'''
    )


def build_module_meta_payload(module_name: str) -> str:
    """Return file path and function/class metadata for a loaded module (no disk reads)."""
    return (
        _RUNTIME_HEADER
        + f"_mname = {module_name!r}\n"
        + r'''
_mod = sys.modules.get(_mname)
if _mod is None:
    raise RuntimeError("module not loaded: " + _mname)
_mf = getattr(_mod, "__file__", None)
_md = getattr(_mod, "__dict__", None)
_funcs = []
_classes = []
if isinstance(_md, dict):
    for k, v in list(_md.items()):
        if k.startswith("__") and k.endswith("__"):
            continue
        if isinstance(v, type) and getattr(v, "__module__", None) == _mname:
            _classes.append(k)
        elif callable(v) and hasattr(v, "__code__") and getattr(v, "__module__", None) == _mname:
            co = v.__code__
            _funcs.append({"name": k, "line": getattr(co, "co_firstlineno", None)})
_emit_json({
    "name": _mname,
    "file": str(_mf) if _mf else None,
    "is_user": bool(_is_user_module(_mname, _mf)),
    "is_package": hasattr(_mod, "__path__"),
    "classes": sorted(_classes)[:120],
    "functions": sorted(_funcs, key=lambda x: x["line"] or 0)[:180],
})
'''
    )


# ---------------------------------------------------------------------------
# 2. Memory scan & patch payloads
# ---------------------------------------------------------------------------

def build_memory_scan_payload(
    query: str = "",
    *,
    exact: bool = False,
    case_sensitive: bool = False,
    value_type: str = "any",
    narrow_to: Sequence[Mapping[str, Any]] | None = None,
) -> str:
    """Build a Cheat Engine-style scanner payload over live Python objects."""
    normalized_narrow = (
        [{"owner_id": str(item["owner_id"]), "key": str(item["key"])} for item in narrow_to]
        if narrow_to is not None
        else None
    )
    return (
        _RUNTIME_HEADER
        + "try:\n    import gc as _gc\nexcept Exception:\n    _gc = None\n"
        + f"_query = {query!r}\n"
        + f"_exact = {bool(exact)!r}\n"
        + f"_cs = {bool(case_sensitive)!r}\n"
        + f"_vtype = {value_type!r}\n"
        + f"_narrow = {normalized_narrow!r}\n"
        + r'''
_q_cmp = _query if _cs else _query.lower()

def _matches(val):
    if _vtype == "str":
        if not isinstance(val, str): return False
    elif _vtype == "int":
        if isinstance(val, bool) or not isinstance(val, int): return False
    elif _vtype == "float":
        if not isinstance(val, float): return False
    elif _vtype == "bool":
        if not isinstance(val, bool): return False
    else:
        if not isinstance(val, (str, int, float, bool)): return False
    if _query == "":
        return isinstance(val, str) and len(val) > 0 if _vtype in ("str", "any") else True
    s = val if isinstance(val, str) else str(val)
    if not _cs:
        s = s.lower()
    return (s == _q_cmp) if _exact else (_q_cmp in s)

_narrow_set = None
if _narrow is not None:
    _narrow_set = set((item["owner_id"], str(item["key"])) for item in _narrow)

_matches_out = []
_scanned = 0
_truncated = False
_MAX = 800
_seen_containers = set()

def _emit(owner_id, owner_type, owner_name, location, key, val, editable):
    global _truncated
    if len(_matches_out) >= _MAX:
        _truncated = True
        return
    sk = str(key)
    if _narrow_set is not None and (owner_id, sk) not in _narrow_set:
        return
    if _is_sensitive(sk):
        return
    if not _matches(val):
        return
    tname = "bool" if isinstance(val, bool) else type(val).__name__
    _matches_out.append({
        "owner_id": owner_id,
        "owner_type": owner_type,
        "owner_name": owner_name[:80],
        "location": location,
        "key": sk[:120],
        "value_type": tname,
        "value": (val[:300] if isinstance(val, str) else repr(val)[:220]),
        "is_redacted": False,
        "editable": bool(editable),
    })

_mod_names = list(sys.modules.keys())
if "__main__" in sys.modules:
    _mod_names = ["__main__"] + [n for n in _mod_names if n != "__main__"]

_obj_pool = []
for mname in _mod_names:
    mod = sys.modules.get(mname)
    if mod is None:
        continue
    mf = getattr(mod, "__file__", None)
    if mname != "__main__":
        if not mf:
            continue
        low = mf.replace("/", "\\").lower()
        if "\\lib\\" in low or "\\site-packages\\" in low:
            continue
    md = getattr(mod, "__dict__", None)
    if isinstance(md, dict):
        oid = str(id(mod))
        _seen_containers.add(id(mod))
        _seen_containers.add(id(md))
        _scanned += 1
        for k, v in list(md.items()):
            if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                continue
            if isinstance(v, (str, int, float, bool)):
                _emit(oid, "module", mname, "module", k, v, True)
            elif isinstance(v, type) and getattr(v, "__module__", None) == mname:
                _obj_pool.append(("class", mname + "." + getattr(v, "__name__", "?"), v))
            elif isinstance(v, (dict, list, tuple)):
                _obj_pool.append(("container", mname + "." + str(k), v))
            elif hasattr(v, "__dict__") and not callable(v) and type(v) is not type(sys):
                _obj_pool.append(("instance", mname + "." + str(k) + " (" + type(v).__name__ + ")", v))

if _gc is not None:
    try:
        for obj in _gc.get_objects():
            if len(_matches_out) >= _MAX:
                _truncated = True
                break
            _scanned += 1
            t = type(obj)
            if t is dict:
                if id(obj) in _seen_containers or len(obj) > 500:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                if "__name__" in obj and "__file__" in obj:
                    mf = obj.get("__file__")
                    if isinstance(mf, str) and ("\\lib\\" in mf.lower() or "\\site-packages\\" in mf.lower()):
                        continue
                for k, v in list(obj.items()):
                    if isinstance(k, str) and k.startswith("__") and k.endswith("__"):
                        continue
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "dict", "dict@" + hex(id(obj)), "dict", k, v, True)
            elif t is list:
                if id(obj) in _seen_containers or len(obj) > 500:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                for idx, v in enumerate(obj):
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "list", "list@" + hex(id(obj)), "list", idx, v, True)
            elif t is tuple:
                if id(obj) in _seen_containers or len(obj) > 200:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                for idx, v in enumerate(obj):
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "tuple", "tuple@" + hex(id(obj)), "tuple", idx, v, False)
            elif isinstance(obj, type):
                mod_name = getattr(obj, "__module__", "") or ""
                if mod_name in ("builtins", "typing", "abc", "collections"):
                    continue
                if id(obj) in _seen_containers:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                cname = mod_name + "." + getattr(obj, "__name__", "?")
                for k, v in list(obj.__dict__.items()):
                    if k.startswith("__") and k.endswith("__"):
                        continue
                    if isinstance(v, (str, int, float, bool)):
                        _emit(oid, "class", cname, "class", k, v, True)
            elif hasattr(obj, "__dict__") and not callable(obj) and type(obj) is not type(sys):
                mod_name = getattr(t, "__module__", "") or ""
                if mod_name in ("builtins", "sys", "os", "io", "re", "json", "logging", "typing", "importlib"):
                    continue
                if id(obj) in _seen_containers:
                    continue
                _seen_containers.add(id(obj))
                oid = str(id(obj))
                iname = t.__name__ + "@" + hex(id(obj))
                d = getattr(obj, "__dict__", None)
                if isinstance(d, dict):
                    _seen_containers.add(id(d))
                    for k, v in list(d.items()):
                        if isinstance(v, (str, int, float, bool)):
                            _emit(oid, "instance", iname, "instance", k, v, True)
    except Exception:
        pass

# Always walk user-module containers/classes/instances too, because CPython untracks
# dicts/tuples of pure immutable values from gc.get_objects().
for kind, label, obj in _obj_pool:
    if len(_matches_out) >= _MAX:
        _truncated = True
        break
    if id(obj) in _seen_containers:
        continue
    _seen_containers.add(id(obj))
    oid = str(id(obj))
    if kind == "class":
        for k, v in list(obj.__dict__.items()):
            if not (k.startswith("__") and k.endswith("__")) and isinstance(v, (str, int, float, bool)):
                _emit(oid, "class", label, "class", k, v, True)
    elif kind == "instance":
        d = getattr(obj, "__dict__", None)
        if isinstance(d, dict) and id(d) not in _seen_containers:
            _seen_containers.add(id(d))
            for k, v in list(d.items()):
                if isinstance(v, (str, int, float, bool)):
                    _emit(oid, "instance", label, "instance", k, v, True)
    elif isinstance(obj, dict):
        for k, v in list(obj.items()):
            if isinstance(v, (str, int, float, bool)):
                _emit(oid, "dict", label, "dict", k, v, True)
    elif isinstance(obj, list):
        for idx, v in enumerate(obj):
            if isinstance(v, (str, int, float, bool)):
                _emit(oid, "list", label, "list", idx, v, True)
    elif isinstance(obj, tuple):
        for idx, v in enumerate(obj):
            if isinstance(v, (str, int, float, bool)):
                _emit(oid, "tuple", label, "tuple", idx, v, False)

_emit_json({"matches": _matches_out, "scanned_objects": _scanned, "truncated": _truncated})
'''
    )


def build_memory_patch_payload(
    owner_id: str,
    location: str,
    key: str,
    value_type: str,
    new_value: str,
) -> str:
    """Build a mutating payload that patches a live object reference (including GC-untracked dicts)."""
    return (
        _RUNTIME_HEADER
        + "try:\n    import gc as _gc\nexcept Exception:\n    _gc = None\n"
        + f"_target_id = int({str(owner_id)!r})\n"
        + f"_loc = {location!r}\n"
        + f"_key = {str(key)!r}\n"
        + f"_vtype = {value_type!r}\n"
        + f"_raw = {str(new_value)!r}\n"
        + r'''
def _parse():
    if _vtype == "str": return _raw
    if _vtype == "int": return int(_raw.strip())
    if _vtype == "float": return float(_raw.strip())
    if _vtype == "bool":
        low = _raw.strip().lower()
        if low in ("true", "1", "yes"): return True
        if low in ("false", "0", "no"): return False
        raise ValueError("expected true/false for bool")
    return _raw

_new_val = _parse()

def _find_owner():
    _seen = set()
    def _walk(obj, depth):
        if depth > 4:
            return None
        oid = id(obj)
        if oid == _target_id:
            return obj
        if oid in _seen:
            return None
        _seen.add(oid)
        if isinstance(obj, dict):
            if len(obj) > 500:
                return None
            for v in list(obj.values()):
                found = _walk(v, depth + 1)
                if found is not None:
                    return found
        elif isinstance(obj, (list, tuple)):
            if len(obj) > 500:
                return None
            for v in obj:
                found = _walk(v, depth + 1)
                if found is not None:
                    return found
        elif isinstance(obj, type):
            for v in list(obj.__dict__.values()):
                if isinstance(v, (dict, list, tuple)):
                    found = _walk(v, depth + 1)
                    if found is not None:
                        return found
        elif hasattr(obj, "__dict__") and not callable(obj) and type(obj) is not type(sys):
            d = getattr(obj, "__dict__", None)
            if isinstance(d, dict):
                return _walk(d, depth + 1)
        return None

    for mname in list(sys.modules.keys()):
        m = sys.modules.get(mname)
        if m is None:
            continue
        if id(m) == _target_id:
            return m
        mf = getattr(m, "__file__", None)
        if mname != "__main__":
            if not mf:
                continue
            low = mf.replace("/", "\\").lower()
            if "\\lib\\" in low or "\\site-packages\\" in low:
                continue
        md = getattr(m, "__dict__", None)
        if isinstance(md, dict):
            found = _walk(md, 0)
            if found is not None:
                return found
    if _gc is not None:
        for obj in _gc.get_objects():
            if id(obj) == _target_id:
                return obj
    return None

_owner = _find_owner()
if _owner is None:
    raise RuntimeError("target object no longer exists in memory (id=" + str(_target_id) + ")")

if _loc == "dict":
    if _key in _owner:
        _owner[_key] = _new_val
    else:
        matched = False
        for k in list(_owner.keys()):
            if str(k) == _key:
                _owner[k] = _new_val
                matched = True
                break
        if not matched:
            _owner[_key] = _new_val
elif _loc == "list":
    _owner[int(_key)] = _new_val
elif _loc in ("module", "class", "instance"):
    setattr(_owner, _key, _new_val)
else:
    raise RuntimeError("location is not writable: " + _loc)

_emit_json({
    "owner_id": str(_target_id),
    "location": _loc,
    "key": str(_key),
    "value_type": "bool" if isinstance(_new_val, bool) else type(_new_val).__name__,
    "new_value": _new_val[:300] if isinstance(_new_val, str) else repr(_new_val)[:220],
})
'''
    )


# ---------------------------------------------------------------------------
# 3. Dynamic Analysis payloads (live process, strictly read-only)
# ---------------------------------------------------------------------------

def build_sample_live_payload(duration_ms: int = 1200, interval_ms: int = 25) -> str:
    """Non-invasive stack sampling + module & GC delta inside a live PID."""
    dur = max(100, min(int(duration_ms), 5000))
    iv = max(10, min(int(interval_ms), 250))
    return (
        _RUNTIME_HEADER
        + "try:\n    import time as _time\nexcept Exception:\n    _time = None\n"
        + "try:\n    import gc as _gc\nexcept Exception:\n    _gc = None\n"
        + "try:\n    import threading as _threading\nexcept Exception:\n    _threading = None\n"
        + f"_dur_s = {dur / 1000.0!r}\n_iv_s = {iv / 1000.0!r}\n"
        + r'''
_before_mods = set(sys.modules.keys())
_before_gc = list(_gc.get_count()) if _gc is not None else None
_before_obj_count = len(_gc.get_objects()) if _gc is not None else None
_self_tid = _threading.get_ident() if _threading is not None else None

_self_counts = {}
_total_counts = {}
_threads_seen = {}
_samples = 0

if _threading is not None:
    try:
        for t in _threading.enumerate():
            if t.ident is not None:
                _threads_seen[str(t.ident)] = t.name
    except Exception:
        pass

_deadline = (_time.monotonic() + _dur_s) if _time is not None else 0
while True:
    _frames = sys._current_frames()
    _samples += 1
    for tid, frame in _frames.items():
        if _self_tid is not None and tid == _self_tid:
            continue
        _threads_seen.setdefault(str(tid), "thread-" + str(tid))
        cur = frame
        seen_in_stack = set()
        is_top = True
        depth = 0
        while cur is not None and depth < 32:
            co = cur.f_code
            loc = co.co_name + "@" + co.co_filename + ":" + str(cur.f_lineno)
            if is_top:
                _self_counts[loc] = _self_counts.get(loc, 0) + 1
                is_top = False
            if loc not in seen_in_stack:
                _total_counts[loc] = _total_counts.get(loc, 0) + 1
                seen_in_stack.add(loc)
            cur = cur.f_back
            depth += 1
    if _time is None or _time.monotonic() >= _deadline:
        break
    _time.sleep(_iv_s)

_after_mods = set(sys.modules.keys())
_after_gc = list(_gc.get_count()) if _gc is not None else None
_after_obj_count = len(_gc.get_objects()) if _gc is not None else None

_top_self = sorted(_self_counts.items(), key=lambda kv: kv[1], reverse=True)[:25]
_top_total = sorted(_total_counts.items(), key=lambda kv: kv[1], reverse=True)[:25]

_emit_json({
    "samples": _samples,
    "duration_ms": int(_dur_s * 1000),
    "interval_ms": int(_iv_s * 1000),
    "threads_seen": [{"ident": k, "name": v} for k, v in list(_threads_seen.items())[:40]],
    "hot_self": [{"frame": k, "count": v} for k, v in _top_self],
    "hot_total": [{"frame": k, "count": v} for k, v in _top_total],
    "modules_added": sorted(list(_after_mods - _before_mods))[:80],
    "modules_removed": sorted(list(_before_mods - _after_mods))[:80],
    "gc_count_before": _before_gc,
    "gc_count_after": _after_gc,
    "object_count_before": _before_obj_count,
    "object_count_after": _after_obj_count,
    "object_count_delta": (_after_obj_count - _before_obj_count) if (_before_obj_count is not None and _after_obj_count is not None) else None,
})
'''
    )


def build_gc_analysis_payload(top_n: int = 25) -> str:
    """Summarize live heap objects by type, shallow size, GC counts, and user class instances."""
    limit = max(5, min(int(top_n), 100))
    return (
        _RUNTIME_HEADER
        + "try:\n    import gc as _gc\nexcept Exception:\n    _gc = None\n"
        + f"_top_n = {limit!r}\n"
        + r'''
if _gc is None:
    raise RuntimeError("gc module is unavailable in this Python runtime")

_objs = _gc.get_objects()
_counts = {}
_sizes = {}
_user_counts = {}
_total_size = 0
for obj in _objs:
    t = type(obj)
    mod = getattr(t, "__module__", "") or ""
    tname = (mod + "." + t.__name__) if mod and mod != "builtins" else t.__name__
    _counts[tname] = _counts.get(tname, 0) + 1
    sz = 0
    try:
        sz = sys.getsizeof(obj)
    except Exception:
        pass
    _sizes[tname] = _sizes.get(tname, 0) + sz
    _total_size += sz
    _mod_obj = sys.modules.get(mod) if mod else None
    if _mod_obj is not None and _is_user_module(mod, getattr(_mod_obj, "__file__", None)):
        _user_counts[tname] = _user_counts.get(tname, 0) + 1

_by_count = sorted(_counts.items(), key=lambda kv: kv[1], reverse=True)[:_top_n]
_by_size = sorted(_sizes.items(), key=lambda kv: kv[1], reverse=True)[:_top_n]
_by_user = sorted(_user_counts.items(), key=lambda kv: kv[1], reverse=True)[:_top_n]

_emit_json({
    "total_objects": len(_objs),
    "total_shallow_bytes": _total_size,
    "gc_counts": list(_gc.get_count()),
    "gc_thresholds": list(_gc.get_threshold()),
    "uncollectable_garbage": len(getattr(_gc, "garbage", ())),
    "top_by_count": [{"type": k, "count": v, "shallow_bytes": _sizes.get(k, 0)} for k, v in _by_count],
    "top_by_size": [{"type": k, "shallow_bytes": v, "count": _counts.get(k, 0)} for k, v in _by_size],
    "top_user_types": [{"type": k, "count": v, "shallow_bytes": _sizes.get(k, 0)} for k, v in _by_user],
})
'''
    )


def build_capabilities_payload() -> str:
    """Summarize live runtime environment (redacted), sys paths/flags, and loaded sensitive capabilities."""
    return (
        _RUNTIME_HEADER
        + "try:\n    import os as _os\nexcept Exception:\n    _os = None\n"
        + r'''
_CATEGORIES = {
    "network": ("socket", "ssl", "http", "urllib", "requests", "httpx", "aiohttp", "websocket", "websockets", "ftplib", "smtplib", "paramiko"),
    "process_exec": ("subprocess", "multiprocessing", "pty", "popen2", "shlex"),
    "native_ffi": ("ctypes", "cffi", "winreg", "msvcrt", "mmap", "cython"),
    "serialization": ("pickle", "marshal", "shelve", "dill", "yaml", "json", "sqlite3"),
    "crypto": ("hashlib", "hmac", "secrets", "cryptography", "nacl", "Crypto"),
    "gui": ("tkinter", "PyQt5", "PyQt6", "PySide2", "PySide6", "wx", "pygame", "kivy"),
    "web_framework": ("flask", "django", "fastapi", "starlette", "tornado", "uvicorn", "aiohttp"),
}

_loaded = set(sys.modules.keys())
_caps = {}
for cat, mods in _CATEGORIES.items():
    hits = [m for m in mods if m in _loaded or any(lm.startswith(m + ".") for lm in _loaded)]
    if hits:
        _caps[cat] = sorted(hits)

_env_out = {}
if _os is not None:
    for k, v in sorted(list(_os.environ.items()))[:120]:
        _env_out[str(k)] = "[REDACTED]" if _is_sensitive(k) else str(v)[:180]

_flags = {}
_fobj = getattr(sys, "flags", None)
if _fobj is not None:
    for fk in ("debug", "inspect", "interactive", "optimize", "dont_write_bytecode", "no_user_site", "no_site", "isolated", "utf8_mode"):
        if hasattr(_fobj, fk):
            _flags[fk] = getattr(_fobj, fk)

_emit_json({
    "python_version": sys.version.split()[0],
    "platform": getattr(sys, "platform", "unknown"),
    "executable": str(getattr(sys, "executable", "")),
    "prefix": str(getattr(sys, "prefix", "")),
    "argv_count": len(getattr(sys, "argv", ())),
    "cwd": _os.getcwd() if _os is not None else "",
    "sys_path": [str(p) for p in list(getattr(sys, "path", ()))[:40]],
    "flags": _flags,
    "modules_loaded_count": len(_loaded),
    "capabilities": _caps,
    "env": _env_out,
    "frozen": bool(getattr(sys, "frozen", False)),
})
'''
    )


def build_bytecode_scan_payload(module_name: str | None = None, max_functions: int = 200) -> str:
    """Scan live function code objects (`co_names`, `co_consts`) for URLs, paths, and dynamic/sensitive calls."""
    limit = max(10, min(int(max_functions), 500))
    return (
        _RUNTIME_HEADER
        + f"_target_mod = {module_name!r}\n_max_fn = {limit!r}\n"
        + r'''
_INTERESTING_CALLS = (
    "eval", "exec", "compile", "__import__", "import_module", "getattr", "setattr", "delattr",
    "system", "popen", "Popen", "run", "call", "check_output", "connect", "urlopen", "request",
    "loads", "load", "dump", "dumps", "CDLL", "WinDLL", "OpenKey", "SetValueEx",
)

def _extract_indicators(co):
    calls = []
    urls = []
    paths = []
    for nm in getattr(co, "co_names", ()):
        if nm in _INTERESTING_CALLS and nm not in calls:
            calls.append(nm)
    for c in getattr(co, "co_consts", ()):
        if isinstance(c, str) and len(c) >= 4 and len(c) <= 240:
            low = c.lower()
            if low.startswith("http://") or low.startswith("https://") or low.startswith("ws://") or low.startswith("wss://"):
                if len(urls) < 12 and c not in urls:
                    urls.append("[REDACTED]" if _is_sensitive(c) else c)
            elif (":\\" in c or c.startswith("/etc/") or c.startswith("/tmp/") or ".dll" in low or ".exe" in low):
                if len(paths) < 12 and c not in paths:
                    paths.append(c)
    return calls, urls, paths

def _scan_code(qualname, mod_name, co, out):
    if len(out) >= _max_fn:
        return
    calls, urls, paths = _extract_indicators(co)
    if calls or urls or paths:
        out.append({
            "module": mod_name,
            "function": qualname,
            "file": getattr(co, "co_filename", None),
            "line": getattr(co, "co_firstlineno", None),
            "interesting_names": calls,
            "urls": urls,
            "paths": paths,
        })

_findings = []
_scanned_fns = 0
for mname in list(sys.modules.keys()):
    if _target_mod and mname != _target_mod and not mname.startswith(_target_mod + "."):
        continue
    mod = sys.modules.get(mname)
    if mod is None:
        continue
    mf = getattr(mod, "__file__", None)
    if not _target_mod and not _is_user_module(mname, mf):
        continue
    md = getattr(mod, "__dict__", None)
    if not isinstance(md, dict):
        continue
    for aname, obj in list(md.items()):
        if aname.startswith("__") and aname.endswith("__"):
            continue
        if callable(obj) and hasattr(obj, "__code__") and getattr(obj, "__module__", None) == mname:
            _scanned_fns += 1
            _scan_code(aname, mname, obj.__code__, _findings)
        elif isinstance(obj, type) and getattr(obj, "__module__", None) == mname:
            for mn, mv in list(obj.__dict__.items()):
                fn = mv.__func__ if isinstance(mv, (classmethod, staticmethod)) else mv
                if callable(fn) and hasattr(fn, "__code__"):
                    _scanned_fns += 1
                    _scan_code(aname + "." + mn, mname, fn.__code__, _findings)

_emit_json({
    "module_filter": _target_mod,
    "scanned_functions": _scanned_fns,
    "findings": _findings,
    "count": len(_findings),
})
'''
    )


def build_find_referrers_payload(
    *,
    owner_id: str | None = None,
    source: str | None = None,
    name: str | None = None,
    max_results: int = 40,
) -> str:
    """Inspect inbound GC referrers for a live object ID or module/class symbol."""
    limit = max(1, min(int(max_results), 150))
    return (
        _RUNTIME_HEADER
        + "try:\n    import gc as _gc\nexcept Exception:\n    _gc = None\n"
        + f"_oid_str = {owner_id!r}\n_src = {source!r}\n_name = {name!r}\n_max = {limit!r}\n"
        + r'''
if _gc is None:
    raise RuntimeError("gc module is unavailable in this Python runtime")

_target = None
if _oid_str is not None:
    _tid = int(_oid_str)
    for m in list(sys.modules.values()):
        if m is not None and id(m) == _tid:
            _target = m
            break
    if _target is None:
        for obj in _gc.get_objects():
            if id(obj) == _tid:
                _target = obj
                break
elif _src is not None and _name is not None:
    if _src == "__main__":
        _root = sys.modules.get("__main__")
    elif _src.startswith("module:"):
        _root = sys.modules.get(_src[7:])
    elif _src.startswith("class:"):
        _full = _src[6:]
        _mname, _cname = _full.rsplit(".", 1)
        _m = sys.modules.get(_mname)
        _root = _m.__dict__.get(_cname) if _m is not None else None
    else:
        _root = sys.modules.get(_src)
    if _root is not None:
        if isinstance(_root, dict):
            _target = _root.get(_name)
        else:
            _target = getattr(_root, _name, None)

if _target is None:
    raise RuntimeError("target object not found")

_refs = _gc.get_referrers(_target)
_out = []
for r in _refs:
    if r is _refs:
        continue
    if len(_out) >= _max:
        break
    t = type(r)
    detail = ""
    if isinstance(r, dict):
        matched_keys = [str(k) for k, v in list(r.items())[:200] if v is _target]
        mod_nm = r.get("__name__") if isinstance(r.get("__name__"), str) else None
        if mod_nm:
            detail = "module:" + mod_nm + " keys=" + ",".join(matched_keys[:5])
        else:
            detail = "keys=" + ",".join(matched_keys[:5])
    elif isinstance(r, (list, tuple)):
        idxs = [str(i) for i, v in enumerate(r[:200]) if v is _target]
        detail = "indices=" + ",".join(idxs[:5])
    elif hasattr(r, "__name__"):
        detail = str(getattr(r, "__name__", ""))[:80]
    _out.append({
        "referrer_id": str(id(r)),
        "type_name": t.__name__,
        "module": getattr(t, "__module__", None),
        "detail": detail[:160],
    })

_emit_json({
    "target_id": str(id(_target)),
    "target_type": type(_target).__name__,
    "referrer_count": len(_out),
    "referrers": _out,
})
'''
    )


def build_watch_symbol_payload(
    source: str,
    name: str,
    *,
    duration_ms: int = 1500,
    interval_ms: int = 100,
) -> str:
    """Poll a module/class symbol over a bounded window and record every observed value change."""
    dur = max(100, min(int(duration_ms), 5000))
    iv = max(25, min(int(interval_ms), 1000))
    return (
        _RUNTIME_HEADER
        + "try:\n    import time as _time\nexcept Exception:\n    _time = None\n"
        + f"_src = {source!r}\n_name = {name!r}\n_dur_s = {dur / 1000.0!r}\n_iv_s = {iv / 1000.0!r}\n"
        + r'''
def _resolve_root(src):
    if src == "__main__":
        return sys.modules.get("__main__")
    if src.startswith("module:"):
        return sys.modules.get(src[7:])
    if src.startswith("class:"):
        full = src[6:]
        mname, cname = full.rsplit(".", 1)
        m = sys.modules.get(mname)
        return m.__dict__.get(cname) if m is not None else None
    return sys.modules.get(src)

_root = _resolve_root(_src)
if _root is None:
    raise RuntimeError("source not found: " + _src)
_parts = [p for p in _name.split(".") if p]
_redacted = _is_sensitive(_parts[-1] if _parts else _name)

def _read():
    cur = _root
    for p in _parts:
        if isinstance(cur, dict) and p in cur:
            cur = cur[p]
        elif hasattr(cur, p):
            cur = getattr(cur, p)
        else:
            return ("<missing>", "<missing>")
    tname = "bool" if isinstance(cur, bool) else type(cur).__name__
    val = "[REDACTED]" if _redacted else repr(cur)[:220]
    return (tname, val)

_start = _time.monotonic() if _time is not None else 0.0
_deadline = _start + _dur_s
_events = []
_last = None
_polls = 0
while len(_events) < 100:
    _polls += 1
    _now_ms = int(((_time.monotonic() - _start) * 1000)) if _time is not None else 0
    _snap = _read()
    if _snap != _last:
        _events.append({"t_ms": _now_ms, "type_name": _snap[0], "value": _snap[1]})
        _last = _snap
    if _time is None or _time.monotonic() >= _deadline:
        break
    _time.sleep(_iv_s)

_emit_json({
    "source": _src,
    "name": _name,
    "polls": _polls,
    "changes": len(_events) - 1 if _events else 0,
    "is_redacted": bool(_redacted),
    "timeline": _events,
})
'''
    )


# ---------------------------------------------------------------------------
# 4. Pure-Python snapshot & memory scan diff
# ---------------------------------------------------------------------------

def diff_snapshots(before: Mapping[str, Any], after: Mapping[str, Any]) -> dict[str, Any]:
    """Compare two `runtime_snapshot` dicts or two `memory_scan` dicts."""
    if "matches" in before and "matches" in after:
        b_map = {(str(m["owner_id"]), str(m["key"])): m for m in before.get("matches", [])}
        a_map = {(str(m["owner_id"]), str(m["key"])): m for m in after.get("matches", [])}
        added = [a_map[k] for k in a_map if k not in b_map]
        removed = [b_map[k] for k in b_map if k not in a_map]
        changed = [
            {"owner_id": k[0], "key": k[1], "before": b_map[k].get("value"), "after": a_map[k].get("value")}
            for k in a_map
            if k in b_map and b_map[k].get("value") != a_map[k].get("value")
        ]
        return {
            "kind": "memory_scan_diff",
            "added": added[:200],
            "removed": removed[:200],
            "changed": changed[:200],
            "counts": {"added": len(added), "removed": len(removed), "changed": len(changed)},
        }

    b_mods = {m["name"] for m in before.get("modules", []) if "name" in m}
    a_mods = {m["name"] for m in after.get("modules", []) if "name" in m}

    b_globals = {g["name"]: g for g in before.get("globals", []) if "name" in g}
    a_globals = {g["name"]: g for g in after.get("globals", []) if "name" in g}
    g_added = [a_globals[k] for k in sorted(a_globals) if k not in b_globals]
    g_removed = [b_globals[k] for k in sorted(b_globals) if k not in a_globals]
    g_changed = [
        {
            "name": k,
            "type_before": b_globals[k].get("type_name"),
            "type_after": a_globals[k].get("type_name"),
            "before": b_globals[k].get("value_preview"),
            "after": a_globals[k].get("value_preview"),
        }
        for k in sorted(a_globals)
        if k in b_globals
        and (
            b_globals[k].get("value_preview") != a_globals[k].get("value_preview")
            or b_globals[k].get("type_name") != a_globals[k].get("type_name")
        )
    ]

    b_cls = {f"{c.get('module')}.{c.get('name')}" for c in before.get("classes", [])}
    a_cls = {f"{c.get('module')}.{c.get('name')}" for c in after.get("classes", [])}
    b_fn = {f"{f.get('module')}.{f.get('name')}" for f in before.get("functions", [])}
    a_fn = {f"{f.get('module')}.{f.get('name')}" for f in after.get("functions", [])}

    b_str = {(s.get("source"), s.get("name")): s for s in before.get("strings", [])}
    a_str = {(s.get("source"), s.get("name")): s for s in after.get("strings", [])}
    s_changed = [
        {
            "source": k[0],
            "name": k[1],
            "before": b_str[k].get("value"),
            "after": a_str[k].get("value"),
        }
        for k in a_str
        if k in b_str and b_str[k].get("value") != a_str[k].get("value")
    ]
    s_added = [a_str[k] for k in a_str if k not in b_str]
    s_removed = [b_str[k] for k in b_str if k not in a_str]

    b_thr = before.get("active_threads")
    a_thr = after.get("active_threads")
    return {
        "kind": "runtime_snapshot_diff",
        "modules_added": sorted(a_mods - b_mods),
        "modules_removed": sorted(b_mods - a_mods),
        "globals_added": g_added[:100],
        "globals_removed": g_removed[:100],
        "globals_changed": g_changed[:100],
        "classes_added": sorted(a_cls - b_cls),
        "classes_removed": sorted(b_cls - a_cls),
        "functions_added": sorted(a_fn - b_fn),
        "functions_removed": sorted(b_fn - a_fn),
        "strings_added": s_added[:100],
        "strings_removed": s_removed[:100],
        "strings_changed": s_changed[:100],
        "threads_delta": (a_thr - b_thr) if isinstance(a_thr, int) and isinstance(b_thr, int) else None,
    }


# ---------------------------------------------------------------------------
# 5. Dynamic script tracer (runs project script in isolated subprocess)
# ---------------------------------------------------------------------------

_TRACER_HARNESS = r'''
import json
import os
import runpy
import sys
import time
import traceback

_cfg = json.loads(sys.argv[1])
_script = _cfg["script"]
_cwd = _cfg["cwd"]
_max_calls = int(_cfg["max_calls"])
_max_exceptions = int(_cfg["max_exceptions"])
_track_io = bool(_cfg["track_io"])
_include_stdlib = bool(_cfg["include_stdlib"])
_script_args = list(_cfg["args"])
_report_file = _cfg["report_file"]

_SENSITIVE = (
    "secret", "password", "passwd", "token", "api_key", "apikey",
    "private_key", "auth", "credential", "cookie", "dsn", "bearer",
    "session_id", "jwt",
)
def _is_sensitive(val):
    low = str(val).lower()
    return any(tok in low for tok in _SENSITIVE)

_call_counts = {}
_edges = {}
_exceptions = []
_audit = []
_done = False
_before_mods = set(sys.modules.keys())
_start = time.perf_counter()

def _is_interesting_file(filename):
    if not filename or filename == __file__:
        return False
    if _include_stdlib:
        return True
    low = filename.replace("/", "\\").lower()
    if "\\lib\\" in low or "\\site-packages\\" in low or filename.startswith("<"):
        return False
    return True

def _tracer(frame, event, arg):
    co = frame.f_code
    fn = co.co_filename
    if not _is_interesting_file(fn):
        return _tracer
    if event == "call":
        key = f"{co.co_name}@{fn}:{co.co_firstlineno}"
        if len(_call_counts) < _max_calls or key in _call_counts:
            _call_counts[key] = _call_counts.get(key, 0) + 1
        prev = frame.f_back
        if prev is not None and _is_interesting_file(prev.f_code.co_filename):
            ekey = f"{prev.f_code.co_name} -> {co.co_name}"
            if len(_edges) < _max_calls or ekey in _edges:
                _edges[ekey] = _edges.get(ekey, 0) + 1
    elif event == "exception" and len(_exceptions) < _max_exceptions:
        exc_type, exc_val, _ = arg
        _exceptions.append({
            "type": getattr(exc_type, "__name__", str(exc_type)),
            "message": str(exc_val)[:240],
            "function": co.co_name,
            "file": fn,
            "line": frame.f_lineno,
        })
    return _tracer

def _audit_hook(event, args):
    if _done or not _track_io or len(_audit) >= 120:
        return
    if event in (
        "open", "os.remove", "os.rename", "os.mkdir", "os.rmdir",
        "subprocess.Popen", "os.system", "socket.connect", "socket.getaddrinfo",
        "urllib.Request", "ctypes.dlopen", "compile", "exec", "import",
    ):
        preview = [("[REDACTED]" if _is_sensitive(a) else str(a)[:120]) for a in args[:3]]
        _audit.append({"event": event, "args": preview})

if hasattr(sys, "addaudithook"):
    sys.addaudithook(_audit_hook)

_exit_code = 0
_uncaught = None
os.chdir(_cwd)
sys.argv = [_script, *_script_args]
sys.path.insert(0, str(os.path.dirname(_script)))

sys.settrace(_tracer)
try:
    runpy.run_path(_script, run_name="__main__")
except SystemExit as exc:
    _exit_code = exc.code if isinstance(exc.code, int) else (0 if exc.code is None else 1)
except BaseException as exc:
    _exit_code = 1
    _uncaught = {
        "type": type(exc).__name__,
        "message": str(exc)[:300],
        "traceback": traceback.format_exc()[-1500:],
    }
finally:
    _done = True
    sys.settrace(None)

_duration_ms = round((time.perf_counter() - _start) * 1000.0, 2)
_after_mods = set(sys.modules.keys())
_report = {
    "script": _script,
    "exit_code": _exit_code,
    "duration_ms": _duration_ms,
    "uncaught_exception": _uncaught,
    "call_counts": [
        {"frame": k, "count": v}
        for k, v in sorted(_call_counts.items(), key=lambda kv: kv[1], reverse=True)[:_max_calls]
    ],
    "call_edges": [
        {"edge": k, "count": v}
        for k, v in sorted(_edges.items(), key=lambda kv: kv[1], reverse=True)[:_max_calls]
    ],
    "exceptions": _exceptions,
    "audit_events": _audit,
    "modules_imported": sorted(list(_after_mods - _before_mods))[:150],
}
with open(_report_file, "w", encoding="utf-8") as fh:
    json.dump(_report, fh)
'''


def run_dynamic_trace(
    script: Path,
    *,
    cwd: Path,
    interpreter: str | None = None,
    args: Sequence[str] | None = None,
    timeout_secs: float = 15.0,
    max_calls: int = 200,
    max_exceptions: int = 50,
    track_io: bool = True,
    include_stdlib: bool = False,
) -> dict[str, Any]:
    """Run a script under `sys.settrace` + `sys.addaudithook` in a child process and return trace data."""
    py_exe = interpreter or sys.executable
    timeout = max(1.0, min(float(timeout_secs), 60.0))
    fd, report_raw = tempfile.mkstemp(prefix="pyhornet_trace_", suffix=".json")
    os.close(fd)
    report_path = Path(report_raw)
    cfg = json.dumps(
        {
            "script": str(script),
            "cwd": str(cwd),
            "args": list(args or ()),
            "max_calls": max(10, min(int(max_calls), 500)),
            "max_exceptions": max(1, min(int(max_exceptions), 200)),
            "track_io": bool(track_io),
            "include_stdlib": bool(include_stdlib),
            "report_file": str(report_path),
        }
    )
    t0 = time.perf_counter()
    timed_out = False
    try:
        with temp_python_file(_TRACER_HARNESS, prefix="pyhornet_tracer_") as harness_path:
            try:
                proc = subprocess.run(
                    [py_exe, str(harness_path), cfg],
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    timeout=timeout,
                    check=False,
                )
                stdout = proc.stdout
                stderr = proc.stderr
                returncode = proc.returncode
            except subprocess.TimeoutExpired as exc:
                timed_out = True
                stdout = (exc.stdout or "") if isinstance(exc.stdout, str) else (exc.stdout or b"").decode("utf-8", "replace")
                stderr = (exc.stderr or "") if isinstance(exc.stderr, str) else (exc.stderr or b"").decode("utf-8", "replace")
                returncode = -1
        report: dict[str, Any] = {}
        if report_path.is_file() and report_path.stat().st_size > 0:
            report = json.loads(report_path.read_text(encoding="utf-8"))
        report.setdefault("script", str(script))
        report.setdefault("duration_ms", round((time.perf_counter() - t0) * 1000.0, 2))
        report["timed_out"] = timed_out
        report["process_returncode"] = returncode
        report["stdout"] = stdout[:8000]
        report["stderr"] = stderr[:4000]
        return report
    finally:
        report_path.unlink(missing_ok=True)
