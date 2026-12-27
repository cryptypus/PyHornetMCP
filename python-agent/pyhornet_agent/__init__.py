"""PyHornet opt-in Python runtime instrumentation, profiling, debugging, and attachment agent."""

from .attach_server import enable_attachment

__version__ = "0.1.0"
__all__ = ["__version__", "enable_attachment"]

