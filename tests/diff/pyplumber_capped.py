"""`pyplumber.py` with every case in its own process under a memory and time limit (Linux only).

On a damaged page of absurd size, pdfplumber's `layout=True` pads with blanks until memory runs out.
That has taken whole machines down. Cases above 1 GB are listed.

    python tests/diff/pyplumber_capped.py [--jobs N] [--gb N] [--seconds N] [--corrupt] ... DIR
"""

import argparse
import collections
import os
import pathlib
import pickle
import resource
import signal
import sys
from concurrent.futures import ThreadPoolExecutor

from pyplumber import compare_file


def child(job, limit_bytes, seconds, out):
    resource.setrlimit(resource.RLIMIT_AS, (limit_bytes, limit_bytes))
    signal.alarm(seconds)
    os.dup2(os.open(os.devnull, os.O_WRONLY), 2)
    with os.fdopen(out, "wb") as pipe:
        pickle.dump(compare_file(job)[2:4], pipe)


def run(job, limit_bytes, seconds):
    """(status, checks, problems, peak MB)"""
    read, write = os.pipe()
    pid = os.fork()
    if pid == 0:
        code = 1
        try:
            os.close(read)
            child(job, limit_bytes, seconds, write)
            code = 0
        finally:
            os._exit(code)
    os.close(write)
    with os.fdopen(read, "rb") as pipe:
        data = pipe.read()
    _, status, usage = os.wait4(pid, 0)
    peak = usage.ru_maxrss // 1024
    if os.WIFSIGNALED(status) and os.WTERMSIG(status) == signal.SIGALRM:
        return "timeout", 0, [], peak
    if status or not data:
        return f"died {status}", 0, [], peak
    checks, problems = pickle.loads(data)
    if any("MemoryError" in p for p in problems):
        return "memory", checks, problems, peak
    return ("FAIL" if problems else "ok"), checks, problems, peak


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("root", type=pathlib.Path)
    ap.add_argument("--first-seed", type=int, default=0)
    ap.add_argument("--seeds", type=int, default=5)
    ap.add_argument("--jobs", type=int, default=6)
    ap.add_argument("--gb", type=float, default=3)
    ap.add_argument("--seconds", type=int, default=100)
    ap.add_argument("--ops", type=int, default=20)
    ap.add_argument("--pages", type=int, default=3)
    ap.add_argument("--corrupt", action="store_true")
    ap.add_argument("--max-size", type=int, default=60_000)
    args = ap.parse_args()
    files = [f for f in sorted(args.root.rglob("*.pdf")) if f.stat().st_size <= args.max_size]
    seeds = range(args.first_seed, args.first_seed + args.seeds)
    jobs = [(str(f), s, args.ops, args.pages, False, args.corrupt) for s in seeds for f in files]
    tally, total = collections.Counter(), 0
    with ThreadPoolExecutor(args.jobs) as pool:
        results = pool.map(lambda job: run(job, int(args.gb * 2**30), args.seconds), jobs)
        for job, (status, checks, problems, peak) in zip(jobs, results, strict=True):
            tally[status.split()[0]] += 1
            total += checks
            if status != "ok" or peak > 1000:
                print(f"{status} {pathlib.Path(job[0]).name} seed {job[1]} peak {peak} MB", flush=True)
                print(*(f"   {p[:900]}" for p in problems), sep="\n", flush=True)
    print(f"{len(jobs)} cases, {total} checks: {dict(tally)}")
    return bool(tally["FAIL"])


if __name__ == "__main__":
    sys.exit(main())
