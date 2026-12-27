"""Diagnostic script: capture GC, thread, and tracemalloc memory snapshot."""
import gc, json, threading, tracemalloc

was_tracing = tracemalloc.is_tracing()
if not was_tracing:
    tracemalloc.start()
cur, peak = tracemalloc.get_traced_memory()
if not was_tracing:
    tracemalloc.stop()

print(json.dumps({
    "threads": threading.active_count(),
    "gc_counts": gc.get_count(),
    "tracemalloc_active": was_tracing,
    "traced_current_bytes": cur,
    "traced_peak_bytes": peak,
}, indent=2))
