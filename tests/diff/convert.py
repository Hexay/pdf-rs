"""Differential test: HTML/XML/HOCR documents of the Rust port against pdfminer's converters.

    cargo build --release -p pdf-layout --example diff_convert
    python tests/diff/convert.py [--exe PATH] [--upstream DIR] [--pages N] [--random N]
"""

import argparse
import io
import logging
import math
import pathlib
import random
import re
import struct
import sys
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, as_completed

from convert_random import Random
from convert_wire import NotRepresentable, Peer, Tree, job
from paths import UPSTREAM, example
from pdfminer.converter import HOCRConverter, HTMLConverter, XMLConverter
from pdfminer.high_level import extract_pages, extract_text_to_fp
from pdfminer.layout import LAParams, LTFigure, LTPage, LTTextBoxHorizontal, LTTextGroupLRTB
from pdfminer.pdfinterp import PDFResourceManager
from pdfminer.utils import bbox2str, matrix2str

CONVERTERS = {
    "html": (HTMLConverter, "showpageno"),
    "xml": (XMLConverter, "stripcontrol"),
    "hocr": (HOCRConverter, "stripcontrol"),
}
LAPARAMS = {
    "none": None,
    "default": {},
    "all": dict(all_texts=True, detect_vertical=True),
    "noflow": dict(boxes_flow=None, all_texts=True),
}
REAL_JOBS = [
    ("html", "utf-8", True, {}),
    ("html", "utf-8", True, dict(scale=1.0)),
    ("html", None, False, dict(scale=1.5, fontscale=0.7, layoutmode="exact", pagemargin=7)),
    ("html", "utf-8", True, dict(scale=2, layoutmode="loose")),
    ("xml", "utf-8", False, {}),
    ("xml", None, True, {}),
    ("hocr", "utf-8", False, {}),
    ("hocr", None, True, {}),
]
ID_NAME = re.compile(rb'<figure name="\d{9,}"')
# Reasons for which refusing an input the original accepts is the documented behaviour.
ALLOWED = {"bytes fontname in HTML", "int beyond 2^53", "nesting depth"}


def reference(pages, kind, codec, flag, extra):
    """The original's bytes or str, or the exception it raises."""
    cls, flag_name = CONVERTERS[kind]
    out = io.BytesIO() if codec else io.StringIO()
    try:
        conv = cls(PDFResourceManager(), out, codec=codec, laparams=None, **{flag_name: flag}, **extra)
        for page in pages:
            conv.receive_layout(page)
            conv.pageno = page.pageid + 1
        conv.close()
    except Exception as e:  # noqa: BLE001
        return e
    return out.getvalue()


def compare(peer, label, pages, jobs, stats, times):
    limit = sys.getrecursionlimit()
    sys.setrecursionlimit(20000)
    try:
        tree = Tree(pages)
        packed = [job(kind, codec, flag, **extra) for kind, codec, flag, extra in jobs]
    except NotRepresentable as e:
        stats[f"skipped: {e}"] += 1
        return None
    finally:
        sys.setrecursionlimit(limit)
    results = peer.convert(tree, packed)
    for spec, (status, got, nanos) in zip(jobs, results, strict=True):
        kind, codec, flag, extra = spec
        start = time.perf_counter()
        want = reference(pages, kind, codec, flag, extra)
        times[f"{kind} py"] += time.perf_counter() - start
        times[f"{kind} rs"] += nanos / 1e9
        if status == 0 and codec:
            try:
                got = got.encode(codec)
            except UnicodeEncodeError as e:
                got = e
        if status == 0:
            same = type(got) is type(want) if isinstance(want, Exception) else got == want
            stats[f"{kind} {'identical' if same else 'DIFFERENT'}"] += 1
        elif isinstance(want, Exception):
            # Encoding happens outside the port, so its errors may preempt or follow the converter's.
            same = status == 1 or got == type(want).__name__ or isinstance(want, UnicodeEncodeError)
            stats[f"{kind} raises {type(want).__name__}{'' if same else ' DIFFERENT'}"] += 1
        else:
            same = status == 1 and got in ALLOWED
            stats[f"{kind} {'unsupported' if same else 'DIFFERENT'}: {got}"] += 1
        if not same:
            print(ascii(("DIFFERENT", label, spec, status, first_difference(want, got))), flush=True)
    return [(status, got) for status, got, _ in results]


def first_difference(a, b):
    if type(a) is not type(b) or isinstance(a, Exception):
        return repr(a)[:300], repr(b)[:300]
    i = next((i for i, (x, y) in enumerate(zip(a, b, strict=False)) if x != y), min(len(a), len(b)))
    return i, a[max(0, i - 80) : i + 60], b[max(0, i - 80) : i + 60]


def real_file(exe, path, max_pages):
    logging.disable(logging.CRITICAL)
    stats, times, peer = Counter(), Counter(), Peer(exe)
    for name, kwargs in LAPARAMS.items():
        laparams = None if kwargs is None else LAParams(**kwargs)
        pages = []
        try:
            for page in pages_of(path, laparams, max_pages):
                pages.append(page)
        except Exception as e:  # noqa: BLE001
            stats[f"file error {type(e).__name__}"] += 1
        stats["pages"] += len(pages)
        results = compare(peer, f"{path.name} {name}", pages, REAL_JOBS, stats, times)
        if name == "none" and results:
            whole_pipeline(path, max_pages, results, stats)
    return stats, times


def pages_of(path, laparams, max_pages):
    if laparams is not None:
        yield from extract_pages(str(path), maxpages=max_pages, laparams=laparams)
        return
    from pdfminer.converter import PDFPageAggregator
    from pdfminer.pdfinterp import PDFPageInterpreter
    from pdfminer.pdfpage import PDFPage

    rsrc = PDFResourceManager()
    device = PDFPageAggregator(rsrc, laparams=None)
    interp = PDFPageInterpreter(rsrc, device)
    with open(path, "rb") as fp:
        for page in PDFPage.get_pages(fp, maxpages=max_pages):
            interp.process_page(page)
            yield device.get_result()


def whole_pipeline(path, max_pages, results, stats):
    """`extract_text_to_fp` itself. Inline images have `id()`s as figure names, so those are masked."""
    for i, kind in ((1, "html"), (4, "xml"), (6, "hocr")):
        out = io.BytesIO()
        try:
            with open(path, "rb") as fp:
                extract_text_to_fp(fp, out, output_type=kind, maxpages=max_pages)
        except Exception:  # noqa: BLE001
            stats["pipeline error"] += 1
            continue
        status, got = results[i]
        got, want = ID_NAME.sub(b"<figure name=ID", got.encode()), ID_NAME.sub(b"<figure name=ID", out.getvalue())
        if status:
            stats["pipeline unsupported"] += 1
        elif got == want:
            stats["pipeline identical"] += 1
        else:
            stats["pipeline DIFFERENT"] += 1
            print(ascii(("DIFFERENT pipeline", path.name, kind, first_difference(want, got))))


def random_trees(exe, first, last):
    stats, times, peer = Counter(), Counter(), Peer(exe)
    for seed in range(first, last):
        source = Random(seed)
        compare(peer, f"seed {seed}", source.pages(), source.jobs(), stats, times)
    return stats, times


def numbers(exe, count):
    r = random.Random(5)
    special = [0.0, -0.0, 5e-324, 2.0**52, 2.0**52 - 0.5, 2.0**53, 1e22, 1.7e308, math.inf, -math.inf, math.nan]
    special += [i / 16 for i in range(-64, 65)] + [i / 2000 for i in range(-3000, 3001)]
    special += [math.nextafter(x, d) for x in special for d in (-math.inf, math.inf)]
    special += [2.0**e * s for e in range(-1074, 1024) for s in (1, -1)] + list(range(-1200, 1201))

    def pick():
        k = r.randrange(5)
        if k == 0:
            return r.choice(special)
        if k == 1:
            return struct.unpack("<d", r.randbytes(8))[0]
        if k == 2:
            return r.randint(-(2**53) + 1, 2**53 - 1) / 2 ** r.randint(0, 70)
        if k == 3:
            return r.randint(-(2**53) + 1, 2**53 - 1)
        return r.uniform(-1000, 1000)

    special += [0] * (-len(special) % 6)
    rows = [tuple(special[i : i + 6]) for i in range(0, len(special), 6)]
    rows += [tuple(pick() for _ in range(6)) for _ in range(count)]
    got = Peer(exe).format_numbers(rows).splitlines()
    want = [bbox2str(m[:4]) + matrix2str(m) for m in rows]
    bad = [(m, w, g) for m, w, g in zip(rows, want, got, strict=True) if w != g]
    for row in bad[:5]:
        print("DIFFERENT number", row)
    return Counter({"number rows identical": len(rows) - len(bad), "number rows DIFFERENT": len(bad)})


def deep_trees(exe):
    """Group and figure nesting on both sides of the depth bound."""
    stats, times, peer = Counter(), Counter(), Peer(exe)
    for depth in (400, 700):
        page = LTPage(1, (0, 0, 10, 10))
        box = LTTextBoxHorizontal()
        box.index = 0
        page.add(box)
        node = box
        for _ in range(depth):
            node = LTTextGroupLRTB([node])
        page.groups = [node]
        compare(peer, f"groups {depth}", [page], REAL_JOBS, stats, times)
        page = LTPage(1, (0, 0, 10, 10))
        inner = page
        for _ in range(depth):
            fig = LTFigure("F", (0, 0, 1, 1), (1, 0, 0, 1, 0, 0))
            inner.add(fig)
            inner = fig
        compare(peer, f"figures {depth}", [page], REAL_JOBS, stats, times)
    return stats, times


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(example("convert")))
    ap.add_argument("--upstream", type=pathlib.Path, default=UPSTREAM)
    ap.add_argument("--pages", type=int, default=0, help="page limit per file, 0 for all, -1 for no files")
    ap.add_argument("--random", type=int, default=20000)
    ap.add_argument("--numbers", type=int, default=300000)
    ap.add_argument("--workers", type=int, default=12)
    args = ap.parse_args()
    stats, times = numbers(args.exe, args.numbers), Counter()
    files = sorted(args.upstream.rglob("*.pdf"), key=lambda p: -p.stat().st_size)
    if args.pages < 0:
        files = []
    with ProcessPoolExecutor(args.workers) as pool:
        jobs = {pool.submit(real_file, args.exe, p, args.pages): p.name for p in files}
        jobs[pool.submit(deep_trees, args.exe)] = "deep trees"
        for i in range(0, args.random, 500):
            jobs[pool.submit(random_trees, args.exe, i, min(i + 500, args.random))] = f"seeds {i}"
        for done in as_completed(jobs):
            s, t = done.result()
            stats.update(s)
            times.update(t)
    print(f"files: {len(files)}")
    for key in sorted(stats):
        print(f"{stats[key]:>9}  {key}")
    for key in sorted(times):
        print(f"{times[key]:>9.2f}s {key}")
    raise SystemExit(any("DIFFERENT" in k and n for k, n in stats.items()))


if __name__ == "__main__":
    main()
