"""Sample Python application for testing PyHornet debugging, profiling, and monitoring."""

import json
import math
import threading
import time


class JobContext:
    def __init__(self, job_id: str, items: list[int]) -> None:
        self.job_id = job_id
        self.items = items
        self.metrics = {"processed": 0, "total": 0.0}


def compute_batch(ctx: JobContext) -> dict:
    total = 0.0
    for idx, val in enumerate(ctx.items):
        total += math.sqrt(abs(val) + 1.0) * (idx + 1)
        ctx.metrics["processed"] = idx + 1
    ctx.metrics["total"] = round(total, 4)
    return ctx.metrics


def main() -> None:
    ctx = JobContext("batch-001", list(range(1, 500)))
    result = compute_batch(ctx)
    bg = threading.Thread(target=lambda: time.sleep(0.05), name="BackgroundWorker")
    bg.start()
    bg.join()
    print(json.dumps({"job": ctx.job_id, "result": result}), flush=True)


if __name__ == "__main__":
    main()
