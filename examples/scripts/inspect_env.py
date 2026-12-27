"""Diagnostic script: print environment variables with secrets redacted by default."""
import os

SENSITIVE = ("secret", "password", "passwd", "token", "api_key", "apikey", "private_key", "auth", "credential", "cookie")
for k in sorted(os.environ):
    v = "[REDACTED]" if any(s in k.lower() for s in SENSITIVE) else os.environ[k]
    print(f"{k}={v}")
