"""Differential test: LTLayoutContainer.analyze against pdf_layout::analysis.

    <venv python> tests/diff/analysis.py EXE [random|pdf|deep|bench] [--cases N] [--seed S]

EXE is the built example crates/pdf-layout/examples/diff_analysis.rs. See analysis_cases.py for the
case format. `id()` inside pdfminer.layout is replaced by creation order, which the port must match
in every case. The original also runs with other id orders and its real ids; where those all agree,
the output does not depend on ids and the unmodified original must match too.
"""

import argparse
import builtins
import collections
import itertools
import multiprocessing
import subprocess
import sys
import time

import analysis_cases as gen
from analysis_text import encode, show
from pdfminer import layout
from pdfminer.layout import LAParams, LTChar, LTCurve, LTFigure, LTPage

MAX_NESTING = 400

_counter = itertools.count()
_container_init = layout.LTTextContainer.__init__


def _init_with_serial(self):
    self.serial = next(_counter)
    _container_init(self)


layout.LTTextContainer.__init__ = _init_with_serial

ID_ORDERS = {
    "creation": lambda o: o.serial,
    "reverse": lambda o: -o.serial,
    "shuffled1": lambda o: o.serial * 2654435761 % 4294967291,
    "shuffled2": lambda o: o.serial * 1597334677 % 4294967291,
    "real": builtins.id,
}
MORE_ORDERS = {f"more{k}": lambda o, k=k: hash((o.serial, k)) for k in range(64)}


def build(container, page=True):
    bbox, items = container
    if page:
        obj = LTPage(1, bbox)
    else:
        obj = LTFigure.__new__(LTFigure)
        layout.LTLayoutContainer.__init__(obj, bbox)
    for n, item in enumerate(items):
        if item[0] == "C":
            child = LTChar.__new__(LTChar)
            child.set_bbox(item[1])
            child._text = item[2]
        elif item[0] == "O":
            child = LTCurve(n, [(0, 0)])
        else:
            child = build(item[1], page=False)
        child.position = n
        obj.add(child)
    return obj


def number_chars(obj, table, keep):
    chars = [o for o in obj if isinstance(o, LTChar)]
    keep.extend(chars)
    table[id(obj)] = {id(o): i for i, o in enumerate(chars)}
    for o in obj:
        if isinstance(o, LTFigure):
            number_chars(o, table, keep)


def analyze(page, params, order):
    """Returns (tree text, seconds)."""
    layout.id = ID_ORDERS.get(order) or MORE_ORDERS[order]
    chars, keep = {}, []
    number_chars(page, chars, keep)
    start = time.perf_counter()
    page.analyze(LAParams(*params))
    elapsed = time.perf_counter() - start
    out = []
    show(page, chars, out)
    return " ".join(out), elapsed


def run_native(exe, cases, *args):
    text = "\n".join(map(encode, cases)) + "\n"
    done = subprocess.run([exe, *args], input=text.encode(), capture_output=True)
    lines = done.stdout.decode().splitlines()
    if done.returncode or len(lines) != len(cases):
        raise RuntimeError(f"native driver failed: {done.stderr.decode()[-2000:]}")
    return lines


def max_group_depth(text):
    depth = deepest = 0
    for t in text.split():
        depth += (t == "(") - (t == ")")
        deepest = max(deepest, depth)
    return deepest


def check(exe, cases, stats, failures, all_orders=True, given=None):
    """`given[i]` may supply the untouched page object that case i was exported from."""
    for i, (case, native) in enumerate(zip(cases, run_native(exe, cases))):
        stats["cases"] += 1
        if gen.is_unsupported(case):
            stats["unsupported"] += 1
            if not native.startswith("U "):
                failures.append(("accepted unsupported input", encode(case), native, ""))
            continue
        try:
            expected = analyze(build(case[1]), case[0], "creation")[0]
        except MemoryError:
            stats["original out of memory"] += 1
            continue
        if native.startswith("U ") and max_group_depth(expected) > MAX_NESTING:
            stats["too deep"] += 1
            continue
        stats["compared"] += 1
        stats["boxes"] += expected.count("T")
        stats["vertical boxes"] += expected.count("TV")
        if native != expected:
            failures.append(("creation order", encode(case), native, expected))
            continue
        if given and given[i] is not None:
            stats["original page objects"] += 1
            real = analyze(given[i], case[0], "creation")[0]
            if real != native:
                failures.append(("page object", encode(case), native, real))
        if not all_orders or case[0][4] is None:
            continue
        others = {k: analyze(build(case[1]), case[0], k)[0] for k in ID_ORDERS if k != "creation"}
        if len({expected, *(v for k, v in others.items() if k != "real")}) == 1:
            if others["real"] == native:
                stats["id-independent"] += 1
            elif any(analyze(build(case[1]), case[0], k)[0] != native for k in MORE_ORDERS):
                stats["id-dependent, found late"] += 1
            else:
                failures.append(("real ids", encode(case), native, others["real"]))
        else:
            stats["id-dependent"] += 1


def random_job(job):
    exe, seed, count = job
    stats, failures = collections.Counter(), []
    cases = [gen.random_case(seed * 1_000_003 + i) for i in range(count)]
    check(exe, cases, stats, failures)
    return stats, failures


def pdf_job(job):
    exe, path = job
    stats, failures = collections.Counter(), []
    pages = gen.pdf_pages(path)
    stats["pdfs"] += 1
    for page in pages:
        stats["pages"] += 1
        exported = gen.export(page)
        gen.mark_positions(page)
        check(exe, [(gen.DEFAULT, exported)], stats, failures, given=[page])
        cases = [(params, exported) for params in gen.PDF_PARAMS[1:]]
        check(exe, cases, stats, failures, all_orders=False)
    return stats, failures


def deep_job(job):
    exe, seed, count = job
    stats, failures = collections.Counter(), []
    check(exe, [gen.big_case(seed, count)], stats, failures, all_orders=False)
    return stats, failures


def bench(exe):
    for kind in range(gen.BIG_KINDS):
        for count in (200, 1000, 2000):
            case = gen.big_case(kind, count)
            native = int(run_native(exe, [case], "time")[0])
            if kind == gen.BLOCKED and count > 200:
                print(f"kind {kind} boxes {count}: rust {native / 1e3:.2f} ms", flush=True)
                continue
            seconds = analyze(build(case[1]), case[0], "creation")[1]
            print(f"kind {kind} boxes {count}: python {seconds * 1e3:.1f} ms, rust {native / 1e3:.2f} ms", flush=True)
    for count in (5000, 10000):
        for kind in range(gen.BIG_KINDS):
            native = int(run_native(exe, [gen.big_case(kind, count)], "time")[0])
            print(f"kind {kind} boxes {count}: rust {native / 1e3:.2f} ms")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("exe")
    parser.add_argument("mode", choices=["random", "pdf", "deep", "bench"])
    parser.add_argument("--cases", type=int, default=20000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--jobs", type=int, default=12)
    parser.add_argument("--part", type=int, default=0, help="pdf mode: which share of the files")
    parser.add_argument("--parts", type=int, default=1)
    parser.add_argument("--failures", help="write failing cases to this file")
    args = parser.parse_args()
    if args.mode == "bench":
        return bench(args.exe)
    if args.mode == "random":
        size = 200
        seeds = range(args.seed * 10_000, args.seed * 10_000 + args.cases // size)
        work, jobs = random_job, [(args.exe, s, size) for s in seeds]
    elif args.mode == "pdf":
        work, jobs = pdf_job, [(args.exe, p) for p in gen.pdf_paths()[args.part :: args.parts]]
    else:
        sizes = (300, 390, 401, 402, 450, 700, 1200)
        work = deep_job
        kinds = [k for k in range(gen.BIG_KINDS) if k != gen.BLOCKED]
        jobs = [(args.exe, k + gen.BIG_KINDS * s, n) for k in kinds for s in (1, 2) for n in sizes]
        jobs += [(args.exe, gen.BLOCKED + gen.BIG_KINDS * s, 100) for s in range(6)]
    stats, failures = collections.Counter(), []
    with multiprocessing.Pool(args.jobs, sys.setrecursionlimit, (20000,)) as pool:
        for done, (s, f) in enumerate(pool.imap_unordered(work, jobs), 1):
            stats += s
            failures += f
            print(f"{done}/{len(jobs)} failures={len(failures)}", file=sys.stderr, flush=True)
    print(dict(stats))
    print("failures:", len(failures))
    if args.failures:
        with open(args.failures, "w", encoding="utf-8") as out:
            for failure in failures:
                print(*failure, sep="\n", end="\n\n", file=out)
    for why, case, native, expected in sorted(failures, key=lambda f: len(f[1]))[:3]:
        print(why, case[:1500], "NATIVE " + native[:1500], "PYTHON " + expected[:1500], sep="\n")
    return bool(failures)


if __name__ == "__main__":
    sys.setrecursionlimit(20000)
    sys.exit(main())
