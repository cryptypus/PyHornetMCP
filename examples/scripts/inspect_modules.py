"""Diagnostic script: list loaded modules in sys.modules."""
import sys

for name in sorted(sys.modules):
    mod = sys.modules[name]
    print(f"{name:<32} {getattr(mod, '__file__', None) or '<builtin>'}")
