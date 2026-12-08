"""Time one model on the first N chunks of one corpus: seconds per 1k chunks, and the load average.

Usage: uv run python costprobe.py <scratch> <model> <repo> <n>
"""
import os
import pathlib
import sys
import time

import hybrid

scratch, model, repo, n = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3], int(sys.argv[4])
texts = [r[4] for r in hybrid.chunks(hybrid.db_path(scratch, repo))][:n]
enc = hybrid.load_model(model)
enc(texts[:8])  # warm up
t0 = time.perf_counter()
enc(texts)
s = time.perf_counter() - t0
print(f'{model} {repo} n={len(texts)} s_per_1k={s / len(texts) * 1000:.1f} '
      f'load={os.getloadavg()[0]:.0f} cpus={os.cpu_count()}')
