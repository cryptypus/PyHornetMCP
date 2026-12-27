"""Framed local IPC client matching `pyhornet-ipc` (4-byte little-endian length + UTF-8 JSON)."""

from __future__ import annotations

import json
import socket
import struct
import threading
import uuid
from typing import Any

IPC_PROTOCOL_VERSION = 1
MAX_IPC_FRAME_BYTES = 2 * 1024 * 1024


class IpcClient:
    """Thread-safe local TCP client that streams framed envelopes to PyHornet."""

    def __init__(self, port: int, host: str = "127.0.0.1", timeout: float = 5.0) -> None:
        self._sock = socket.create_connection((host, port), timeout=timeout)
        self._lock = threading.Lock()

    def send(self, kind: str, payload: dict[str, Any]) -> None:
        envelope = {
            "version": IPC_PROTOCOL_VERSION,
            "id": str(uuid.uuid4()),
            "kind": kind,
            "payload": payload,
        }
        body = json.dumps(envelope, default=str).encode("utf-8")
        if len(body) > MAX_IPC_FRAME_BYTES:
            raise ValueError(f"IPC frame exceeds max size ({len(body)} bytes)")
        frame = struct.pack("<I", len(body)) + body
        with self._lock:
            self._sock.sendall(frame)

    def __enter__(self) -> IpcClient:
        return self

    def __exit__(self, *_exc: object) -> None:
        self.close()

    def close(self) -> None:
        try:
            self._sock.close()
        except OSError:
            pass


def redact_mapping(data: dict[str, Any], enabled: bool = True) -> dict[str, Any]:
    """Redact values whose keys resemble secrets, tokens, or credentials."""
    if not enabled:
        return dict(data)
    sensitive = (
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
    )
    out: dict[str, Any] = {}
    for k, v in data.items():
        lk = str(k).lower()
        if any(tok in lk for tok in sensitive):
            out[str(k)] = "[REDACTED]"
        else:
            out[str(k)] = repr(v)[:200] if not isinstance(v, (str, int, float, bool, type(None))) else v
    return out
