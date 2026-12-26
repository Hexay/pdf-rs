"""Random sequences of pdfplumber calls against pdfminer_rs.pdfplumber, with changes to the dicts, crops
and cache flushes in between. Values are compared bit for bit, including int versus float, key
order and which char dicts the results share with `page.chars`.

Use pyplumber_capped.py for `--corrupt` or many seeds: some cases use all memory.

    python tests/diff/pyplumber.py [--seeds N] [--jobs N] [--ops N] [--pages N] FILE_OR_DIR...
"""

import argparse
import collections
import io
import logging
import pathlib
import random
import re
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from typing import Any

import pdfplumber
from pdfminer import layout
from plumber_ops import OPS, canon, run_op

import pdfminer_rs.pdfplumber as native


def same(a: Any, b: Any) -> bool:
    if isinstance(a, tuple) and isinstance(b, tuple) and a[:1] == b[:1] == ("raised",):
        return a[:3] == b[:3]
    return a == b


def differs_at(a: Any, b: Any, path: str = "") -> str:
    if isinstance(a, list | tuple) and isinstance(b, list | tuple) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b, strict=True)):
            if x != y:
                return differs_at(x, y, f"{path}/{i}")
    return f"{path}: {str(a)[:300]} != {str(b)[:300]}"


def corrupt(r: random.Random, data: bytes) -> bytes:
    out = bytearray(data)
    for _ in range(r.choice([1, 3, 10, 40])):
        at = r.randrange(len(out))
        kind = r.randrange(5)
        if kind == 0:
            out[at] = r.randrange(256)
        elif kind == 1:
            del out[at : at + r.choice([1, 2, 30])]
        elif kind == 2:
            out[at:at] = r.choice([b" ", b"0", b"-", b".", b"/", b">>", b"endobj", b"[", b"("])
        elif kind == 3 and (digits := re.compile(rb"\d+").search(bytes(out), at)):
            out[digits.start() : digits.end()] = r.choice([b"0", b"-1", b"99999", b"1.5", b"null"])
        elif kind == 4 and r.random() < 0.1:
            del out[at:]
        if not out:
            return data
    return bytes(out)


CONFIGS = [{}, {}, {}, {"laparams": {}}, {"laparams": {"all_texts": True, "detect_vertical": True}},
           {"unicode_norm": "NFKC"}, {"unicode_norm": "NFD", "laparams": {"boxes_flow": None}}]


def number_layout_objects() -> None:
    """The original breaks ties between text boxes by address. Use creation order instead, the
    rule in docs/CONTRACT.md; without this it disagrees with itself (see --itself)."""
    known: dict[int, tuple[int, Any]] = {}
    layout.id = lambda o: known.setdefault(id(o), (len(known), o))[0]


def compare_file(job: tuple[Any, ...]) -> tuple[str, int, int, list[str], dict[str, Any], float]:
    path, seed, op_count, max_pages, against_itself, corrupted = job
    logging.disable(logging.CRITICAL)
    number_layout_objects()
    native.reset_stats()
    start = time.perf_counter()
    r = random.Random(f"{pathlib.Path(path).name}/{seed}")
    config = CONFIGS[seed % len(CONFIGS)]
    data = pathlib.Path(path).read_bytes()
    if corrupted and data:
        data = corrupt(r, data)
    problems: list[str] = []
    opened = []
    for lib in (pdfplumber, pdfplumber if against_itself else native):
        try:
            pdf = lib.open(io.BytesIO(data), **config)
            opened.append((pdf, canon([pdf.metadata, pdf.pages])))
        except Exception as e:
            opened.append((None, (type(e).__name__, str(e))))
    checks = 1
    (a, a_info), (b, b_info) = opened
    if a_info != b_info:
        problems.append(f"open: {differs_at(a_info, b_info)}")
    elif a is not None:
        indices = sorted(r.sample(range(len(a.pages)), min(len(a.pages), max_pages)))
        weights = [w for w, _ in OPS]
        for index in indices:
            pools = [a.pages[index]], [b.pages[index]]
            history = []
            for _ in range(op_count):
                which = r.choices(range(len(OPS)), weights)[0]
                op_seed, slot = r.getrandbits(32), r.randrange(len(pools[0]))
                name = getattr(OPS[which][1], "__name__", "")
                name = f"{name if name != '<lambda>' else ''}#{which}:{op_seed}@{slot}"
                history.append(name)
                got = [run_op(OPS[which][1], op_seed, pool, slot) for pool in pools]
                checks += 1
                if not same(*got) or len(pools[0]) != len(pools[1]):
                    problems.append(f"{config} page {index + 1} {' '.join(history)}\n      {differs_at(*got)}")
                    break
    return path, seed, checks, problems, native.stats(), time.perf_counter() - start


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", nargs="+", type=pathlib.Path)
    parser.add_argument("--seeds", type=int, default=7)
    parser.add_argument("--first-seed", type=int, default=0)
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("--ops", type=int, default=14)
    parser.add_argument("--pages", type=int, default=3)
    parser.add_argument("--itself", action="store_true", help="is the original deterministic?")
    parser.add_argument("--corrupt", action="store_true", help="damage the files first")
    parser.add_argument("--max-size", type=int, default=1 << 40)
    args = parser.parse_args()
    files = [f for p in args.paths for f in (sorted(p.rglob("*.pdf")) if p.is_dir() else [p])]
    seeds = range(args.first_seed, args.first_seed + args.seeds)
    files = [f for f in files if f.stat().st_size <= args.max_size]
    options = (args.ops, args.pages, args.itself, args.corrupt)
    jobs = [(str(f), s, *options) for s in seeds for f in files]
    totals: collections.Counter[str] = collections.Counter()
    reasons: collections.Counter[str] = collections.Counter()
    slow = []
    # multiprocessing.Pool waits forever when a worker dies; max_tasks_per_child deadlocks on 3.12.
    with ProcessPoolExecutor(args.jobs) as pool:
        for path, seed, checks, problems, stats, seconds in pool.map(compare_file, jobs):
            totals["checks"] += checks
            totals["failures"] += len(problems)
            slow.append((seconds, path))
            for name in ("native", "fallback", "native_pages", "fallback_pages"):
                totals[name] += stats[name]
            reasons.update({re.sub(r"\d+", "N", k)[:90]: v for k, v in stats["reasons"].items()})
            for problem in problems:
                print(f"FAIL {path} seed {seed}\n   {problem}", flush=True)
    print(f"{len(files)} files, {len(jobs)} runs: {dict(totals)}")
    print("declined:", *(f"\n  {n:6} {k}" for k, n in reasons.most_common(25)))
    print("slowest:", [(round(s, 1), pathlib.Path(p).name) for s, p in sorted(slow)[-4:]])
    return bool(totals["failures"])


if __name__ == "__main__":
    sys.exit(main())
