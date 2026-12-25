"""Differential test of crates/pdf-plumber/src/table against pdfplumber.

python table.py <diff_table.exe> [random case count] [pdf root] [name filter]
WORKERS and SECONDS_PER_PDF are read from the environment.
"""
import logging
import math
import os
import random
import sys
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, as_completed
from pathlib import Path

import pdfplumber
import table_protocol as P

STRATEGIES = ["lines", "lines_strict", "text", "explicit"]
SECONDS_PER_PDF = int(os.environ.get("SECONDS_PER_PDF", 150))
PASSWORDS = ["", "foo", "test", "usersecret"]
CHUNK = 500


def random_settings(r, bbox, coordinate):
    tolerance = lambda: r.choice(
        [0, 0.0, 1, 3, 3.0, 5, 0.5, 0.1, 10, r.uniform(0, 8), r.uniform(0, 1), r.uniform(0, 60)]
        + [math.inf] * (r.random() < 0.1)
        + [math.nan] * (r.random() < 0.1)
    )
    s = {}
    for prefix in ["snap", "join", "intersection"]:
        for axis in ["", "x_", "y_"]:
            if r.random() < 0.4:
                s[f"{prefix}_{axis}tolerance"] = tolerance()
    if r.random() < 0.4:
        s["edge_min_length"] = tolerance()
    if r.random() < 0.4:
        s["edge_min_length_prefilter"] = tolerance()
    if r.random() < 0.5:
        s["min_words_vertical"] = r.choice([0, 1, 2, 3, 5])
    if r.random() < 0.5:
        s["min_words_horizontal"] = r.choice([0, 1, 2, 3])
    for o in ["vertical", "horizontal"]:
        s[o + "_strategy"] = r.choice(STRATEGIES)
        if s[o + "_strategy"] == "explicit" or r.random() < 0.15:
            s[f"explicit_{o}_lines"] = [
                r.choice([coordinate, coordinate, lambda: random_object(r, coordinate)])()
                for _ in range(r.randint(2, 7))
            ]
    return s


def random_object(r, c):
    kind = r.choice(["line", "rect", "curve", "rect_edge"])
    xs, ys = [c(), c()], [c(), c()]
    if r.random() < 0.9:
        xs.sort()
        ys.sort()
    if kind in ("line", "rect_edge") and r.random() < 0.8:
        flat = r.choice([xs, ys])
        flat[1] = flat[0]
    (x0, x1), (top, bottom) = xs, ys
    o = dict(object_type=kind, x0=x0, x1=x1, top=top, bottom=bottom, doctop=top)
    o |= dict(width=x1 - x0, height=bottom - top, y0=800 - bottom, y1=800 - top)
    if r.random() < 0.1:
        o["height"] = c()
    if kind == "rect_edge":
        o["orientation"] = "h" if top == bottom else "v"
    if kind == "curve":
        points = [(c(), c())]
        for _ in range(r.randint(0, 6)):
            x, y = points[-1]
            points.append(r.choice([(x, c()), (c(), y), (c(), c()), (x, y)]))
        o["pts"] = points
    return o


def coordinate_source(r):
    grid = [r.uniform(0, 600) for _ in range(r.randint(2, 12))]
    step = r.choice([1, 2, 5, 7.3])
    pool = [
        lambda: r.randint(0, 40),
        lambda: r.randint(0, 40) * step,
        lambda: r.choice(grid),
        lambda: r.choice(grid) + r.uniform(-3, 3),
        lambda: r.choice(grid) + r.choice([-3, -1, 1, 3, 1e-13, -1e-13]),
        lambda: r.uniform(-50, 700),
        lambda: r.choice([0, 0.0, -0.0, 1, 1.0, 3, 3.0, -1]),
    ]
    odd = [math.nan, math.inf, -math.inf, 1e308, -1e308, 2**40, 5e-324, 1e299]
    chosen = r.sample(pool, r.randint(1, 3))
    if r.random() < 0.04:
        chosen.append(lambda: r.choice(odd) if r.random() < 0.1 else r.choice(grid))
    return lambda: r.choice(chosen)()


def random_grid(r):
    """Ruled tables with jitter, gaps, split lines and duplicates."""
    edges = []
    jitter = r.choice([0, 0, 1e-12, 0.4, 2])
    whole = r.random() < 0.3
    fix = (lambda v: round(v)) if whole else (lambda v: v)
    for _ in range(r.randint(1, 3)):
        ox, oy = r.uniform(0, 300), r.uniform(0, 300)
        xs = [ox + sum(r.uniform(4, 40) for _ in range(i)) for i in range(r.randint(2, 9))]
        ys = [oy + sum(r.uniform(4, 30) for _ in range(i)) for i in range(r.randint(2, 9))]
        xs.sort()
        ys.sort()
        keep = r.choice([1, 0.95, 0.7])
        for vertical, lines, cuts in [(True, xs, ys), (False, ys, xs)]:
            for at in lines:
                for a, b in zip(cuts, cuts[1:]) if r.random() < 0.6 else [(cuts[0], cuts[-1])]:
                    if r.random() > keep:
                        continue
                    at_, a_, b_ = (fix(v + r.uniform(-jitter, jitter)) for v in (at, a, b))
                    x0, x1, top, bottom = (at_, at_, a_, b_) if vertical else (a_, b_, at_, at_)
                    e = dict(x0=x0, x1=x1, top=top, bottom=bottom, width=x1 - x0)
                    e |= dict(height=bottom - top, orientation="v" if vertical else "h")
                    e["object_type"] = r.choice(["line", "rect_edge", "curve_edge"])
                    edges += [e] * (1 if r.random() < 0.95 else 2)
    if r.random() < 0.3:
        r.shuffle(edges)
    return edges


def random_words(r, c):
    words = []
    lefts, tops = [c() for _ in range(r.randint(1, 5))], [c() for _ in range(r.randint(1, 8))]
    for _ in range(r.randint(0, 40)):
        x0 = r.choice(lefts) if r.random() < 0.8 else c()
        top = r.choice(tops) + (r.uniform(-1.2, 1.2) if r.random() < 0.5 else 0)
        width = r.choice([r.randint(1, 30), r.uniform(0, 60), 0])
        words.append(dict(x0=x0, x1=x0 + width, top=top, bottom=top + r.choice([8, 0, 9.96])))
    return words


def random_cells(r):
    size = r.randint(1, 12)
    spread = r.choice([3, 6, 12, 40])
    cells = {}
    for _ in range(r.randint(1, size * 6)):
        x0, y0 = r.randint(0, spread), r.randint(0, spread)
        cell = (x0, y0, x0 + r.randint(1, 3), y0 + r.randint(1, 3))
        as_float = r.random() < 0.3
        cells.setdefault(cell, tuple(map(float, cell)) if as_float else cell)
    return list(cells.values())


def random_cases(seed, count):
    r = random.Random(seed)
    cases = []
    while len(cases) < count:
        c = coordinate_source(r)
        kind = r.random()
        if kind < 0.1:
            objects = [random_object(r, c) for _ in range(r.randint(0, 12))]
            pick = lambda t: [o for o in objects if o["object_type"] == t]
            cases.append(P.shapes_case(pick("line"), pick("rect"), pick("curve")))
        elif kind < 0.2:
            cells = random_cells(r)
            cases.append(P.group_case(cells))
            chars = [random_words(r, lambda: r.randint(0, 50) / 2) for _ in range(2)]
            cases.append(P.extract_case(cells, chars[0] + chars[1]))
        else:
            if r.random() < 0.6:
                edges = random_grid(r)
            else:
                objects = [random_object(r, c) for _ in range(r.randint(0, 40))]
                edges = [e for o in objects for e in P.utils.obj_to_edges(o)]
            bbox = r.choice([(0, 0, 612, 792), (0, 0, 595.276, 841.89), (10.5, 3, 300, 400.25)])
            settings = random_settings(r, bbox, c)
            *case, finder = P.find_case(
                P.tag(edges), random_words(r, c), bbox, settings, r.random() < 0.7
            )
            cases.append(tuple(case))
            for t in (finder.tables if finder else [])[:2]:
                x0, top, x1, bottom = t.bbox
                at = lambda: r.choice([r.uniform(x0, x1), r.choice(t.cells)[0]])
                chars = []
                for _ in range(r.randint(0, 60)):
                    x, y, w = at(), r.uniform(top - 4, bottom + 4), r.choice([0, 4.5, 6])
                    chars.append(dict(x0=x, x1=x + w, top=y, bottom=y + 8))
                cases.append(P.extract_case(t.cells, chars))
    return cases


def page_settings(r, page):
    base = [{}] + [
        {"vertical_strategy": v, "horizontal_strategy": h}
        for v in STRATEGIES[:3]
        for h in STRATEGIES[:3]
        if (v, h) != ("lines", "lines")
    ]
    pool = [v for o in page.edges for v in (o["x0"], o["top"])] or [10, 50.5, 200]
    coordinate = lambda: r.choice(pool)
    return base + [random_settings(r, page.bbox, coordinate) for _ in range(7)]


def open_pdf(path):
    for password in PASSWORDS[:-1]:
        try:
            return pdfplumber.open(path, password=password)
        except Exception as error:
            if "Password" not in repr(error):
                raise
    return pdfplumber.open(path, password=PASSWORDS[-1])


def pdf_cases(path, stats):
    """Yields batches of cases, one per page."""
    r = random.Random(path.name)
    deadline = time.time() + SECONDS_PER_PDF
    with open_pdf(path) as pdf:
        for page in pdf.pages:
            if time.time() > deadline:
                stats["pages past the time limit"] += 1
                continue
            try:
                edges, chars = P.tag(page.edges), page.chars
                all_words = {}
                for tolerance in [3, 1.5]:
                    kw = dict(x_tolerance=tolerance, y_tolerance=tolerance)
                    all_words[tolerance] = page.extract_words(**kw)
            except Exception as error:
                stats["pages that raise " + type(error).__name__] += 1
                continue
            stats["pages"] += 1
            stats["edges"] += len(edges)
            stats["words"] += len(all_words[3])
            cases = [P.shapes_case(page.lines, page.rects, page.curves)]
            for i, settings in enumerate(page_settings(r, page)):
                if time.time() > deadline:
                    stats["settings past the time limit"] += 1
                    continue
                words = all_words[3 if i < 9 else r.choice([3, 1.5])]
                start = time.perf_counter()
                *case, finder = P.find_case(edges, words, page.bbox, settings, r.random() < 0.8)
                stats["python ms"] += (time.perf_counter() - start) * 1000
                cases.append(tuple(case))
                for t in (finder.tables if finder else [])[:4]:
                    stats["tables"] += 1
                    cases.append(P.extract_case(t.cells, chars))
            page.close()
            yield cases


def run_pdf(exe, path):
    logging.disable(logging.CRITICAL)
    stats, failures, total, refused = Counter(), [], 0, 0
    try:
        for i, cases in enumerate(pdf_cases(path, stats)):
            n, skipped, bad, nanos = P.compare(exe, cases, f"{path.name} batch {i}")
            total, refused, failures = total + n, refused + skipped, failures + bad
            stats["native ms"] += nanos / 1e6
    except Exception as error:
        stats[f"{type(error).__name__}: {path.name}"] += 1
    stats["pdfs"] += 1
    return "pdf", total, refused, failures, stats


def run_random(exe, seed):
    n, refused, failures, _ = P.compare(exe, random_cases(seed, CHUNK), f"seed {seed}")
    return "random", n, refused, failures, Counter()


def main():
    exe = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 50_000
    root = Path(sys.argv[3]) if len(sys.argv) > 3 else None
    name = sys.argv[4] if len(sys.argv) > 4 else ""
    pdfs = sorted(p for p in root.rglob("*.pdf") if name in p.name) if root else []
    totals, stats, failures = {}, Counter(), []
    with ProcessPoolExecutor(int(os.environ.get("WORKERS", 6))) as pool:
        jobs = [pool.submit(run_pdf, exe, p) for p in pdfs]
        jobs += [pool.submit(run_random, exe, s) for s in range(count // CHUNK)]
        for job in as_completed(jobs):
            kind, n, refused, bad, more = job.result()
            old = totals.get(kind, (0, 0, 0))
            totals[kind] = (old[0] + n, old[1] + refused, old[2] + len(bad))
            stats += more
            failures += bad
    for kind, (n, refused, bad) in totals.items():
        print(f"{kind}: {n} cases, {refused} refused (non-finite or huge), {bad} different")
    print({k: round(v) for k, v in sorted(stats.items())})
    for failure in failures[:4]:
        print(failure)
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()
