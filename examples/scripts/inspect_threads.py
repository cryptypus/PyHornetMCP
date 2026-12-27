"""Diagnostic script: dump active threads and stack traces."""
import sys, threading, traceback

frames = sys._current_frames()
threads = {t.ident: t for t in threading.enumerate()}
for tid, frame in sorted(frames.items()):
    t = threads.get(tid)
    daemon = " [daemon]" if t and t.daemon else ""
    print(f"Thread {tid} ({t.name if t else 'unregistered'}){daemon}:")
    print("".join(traceback.format_stack(frame)))
