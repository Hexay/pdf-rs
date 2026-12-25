"""Compares crates/pdf-plumber text code with pdfplumber itself, bit for bit.

    <venv python> tests/diff/plumbertext.py <diff_plumbertext.exe> [--pdfs DIR] [--random N] [--jobs N]
"""
import argparse
import collections
import concurrent.futures
import inspect
import logging
import pathlib
import random
import struct
import subprocess
import warnings

import pdfplumber
from pdfplumber.utils import text as T
from pdfplumber.utils.clustering import cluster_objects
from pdfplumber.utils.geometry import objects_to_bbox

import plumbertext_gen as gen

EXTRACTOR_DEFAULTS = {
    k: p.default for k, p in inspect.signature(T.WordExtractor).parameters.items()
}
MAP_DEFAULTS = {
    k: p.default for k, p in inspect.signature(T.WordMap.to_textmap).parameters.items() if k != "self"
}
CHAR_KEYS = ["x0", "x1", "top", "bottom", "doctop", "width", "height", "size"]


def num(x):
    if x is None:
        return "-"
    return f"i{x}" if isinstance(x, int) else "f" + struct.pack(">d", x).hex()


def text(s):
    return "x" + s.encode("utf-8").hex()


def flag(b):
    return "1" if b else "0"


def indices(ids):
    return "[" + ",".join(map(str, ids)) + "] "


class Batch:
    """Collects request lines and the original's answers for one process run."""

    def __init__(self):
        self.requests, self.expected, self.context = [], [], []

    def set_chars(self, chars, extra_attrs):
        self.chars, self.index = chars, {id(c): i for i, c in enumerate(chars)}
        groups = {}
        self.requests.append("chars")
        for c in chars:
            extra = groups.setdefault(tuple(c[a] for a in extra_attrs), len(groups))
            fields = [num(c[k]) for k in CHAR_KEYS]
            self.requests.append(" ".join(["c", *fields, flag(c["upright"]), text(c["text"]), str(extra)]))

    def add(self, request, original, context):
        try:
            answer = original()
        except (ValueError, ZeroDivisionError, OverflowError, IndexError, TypeError) as e:
            answer = "!raises " + type(e).__name__
        self.requests.append(request)
        self.expected.append(answer.rstrip())
        self.context.append(context)

    def word(self, w):
        numbers = [num(w[k]) for k in ["x0", "x1", "top", "doctop", "bottom", "height", "width"]]
        members = indices(self.index[id(c)] for c in w["chars"])
        return " ".join([text(w["text"]), *numbers, flag(w["upright"]), w["direction"], members])

    def textmap(self, m):
        pairs = [f"{ord(t)}:{-1 if c is None else self.index[id(c)]} " for t, c in m.tuples]
        return "".join(pairs) + text(m.as_string)


def word_request(kwargs):
    e = T.WordExtractor(**kwargs)
    numbers = [e.x_tolerance, e.y_tolerance, e.x_tolerance_ratio, e.y_tolerance_ratio]
    flags = [e.keep_blank_chars, e.use_text_flow, e.vertical_ttb, e.horizontal_ltr]
    dirs = [e.line_dir, e.char_dir, e.line_dir_rotated, e.char_dir_rotated]
    tail = [text(e.split_at_punctuation), flag(bool(e.expansions))]
    return " ".join([*map(num, numbers), *map(flag, flags), *dirs, *tail])


def map_request(kwargs, bbox):
    o = {**MAP_DEFAULTS, **{k: v for k, v in kwargs.items() if k in MAP_DEFAULTS}}
    numbers = [*bbox, o["x_density"], o["y_density"], o["x_shift"], o["y_shift"], o["y_tolerance"]]
    dirs = [o["line_dir"], o["char_dir"]]
    dirs += [o["line_dir_render"] or o["line_dir"], o["char_dir_render"] or o["char_dir"]]
    return " ".join(
        [flag(o["layout"]), num(o["layout_width"]), num(o["layout_height"])]
        + [str(o["layout_width_chars"]), str(o["layout_height_chars"]), *map(num, numbers), *dirs]
        + [flag(o[k]) for k in ["use_text_flow", "presorted", "expand_ligatures"]]
    )


def add_option_set(batch, chars, words, maps):
    """Every text function once, for one WordExtractor and to_textmap option set."""
    batch.set_chars(chars, words.get("extra_attrs", []))
    try:
        request = word_request(words)
    except ValueError:
        return
    note = (words, maps)
    kwargs = {**words, **maps}
    extractor = T.WordExtractor(**words)
    batch.add(
        "words " + request,
        lambda: "".join(map(batch.word,extractor.extract_words(chars, return_chars=True))),
        ("words", *note),
    )
    bbox = maps.get("layout_bbox") or objects_to_bbox(chars)
    batch.add(
        f"map {request} {map_request(kwargs, bbox)}",
        lambda: batch.textmap(T.chars_to_textmap(chars, **kwargs)),
        ("map", *note),
    )
    shared = {k: v for k, v in kwargs.items() if k in MAP_DEFAULTS}
    batch.add(
        f"wordmap {request} {map_request(shared, shared.get('layout_bbox', (0, 0, 0, 0)))}",
        lambda: batch.textmap(extractor.extract_wordmap(chars).to_textmap(**shared)),
        ("wordmap", *note),
    )
    flat = {k: v for k, v in kwargs.items() if k != "layout"}
    x, y = (flat.get(k, 3) for k in ["x_tolerance", "y_tolerance"])
    dirs = [maps.get("line_dir_render") or extractor.line_dir]
    dirs += [maps.get("char_dir_render") or extractor.char_dir]
    batch.add(
        f"text {request} {num(x)} {num(y)} {' '.join(dirs)}",
        lambda: text(T.extract_text(chars, **flat)),
        ("text", *note),
    )


def add_plain_ops(batch, chars, rng):
    for extras in [("fontname", "size"), (), ("size",)]:
        batch.set_chars(chars, extras)
        tolerance = rng.choice([1, 1, *gen.TOLERANCES])
        batch.add(
            f"dedupe {num(tolerance)}",
            lambda: indices(batch.index[id(c)] for c in T.dedupe_chars(chars, tolerance, extras)),
            ("dedupe", tolerance, extras),
        )
    for x, y in [(3, 3), (rng.choice(gen.TOLERANCES), rng.choice(gen.TOLERANCES))]:
        batch.add(
            f"simple {num(x)} {num(y)}",
            lambda: text(T.extract_text_simple(chars, x, y)),
            ("simple", x, y),
        )


def add_number_ops(batch, rng):
    keys = [gen.number(rng, "mixed", rng.uniform(-20, 20)) for _ in range(rng.randint(0, 40))]
    items = list(enumerate(keys))
    tolerance, preserve = rng.choice(gen.TOLERANCES), rng.random() < 0.5
    batch.add(
        f"cluster {num(tolerance)} {flag(preserve)} {len(keys)} {' '.join(map(num, keys))}",
        lambda: "".join(
            indices(i for i, _ in group)
            for group in cluster_objects(items, lambda t: t[1], tolerance, preserve)
        ),
        ("cluster", tolerance, preserve, keys),
    )


def check(batch, exe, label):
    data = "\n".join(batch.requests).encode()
    run = subprocess.run([exe], input=data, capture_output=True)
    lines = run.stdout.decode().split("\n")[:-1]
    counts, failures = collections.Counter(), []
    if run.returncode or len(lines) != len(batch.expected):
        failures.append((label, "process", run.stderr.decode()[-500:], ""))
    for got, want, context in zip(lines, batch.expected, batch.context):
        got, kind = got.rstrip(), context[0]
        if got == want:
            counts[f"{kind}: {'raises' if want.startswith('!') else 'equal'}"] += 1
        elif got.startswith("!unsupported"):
            counts[f"{kind}: {got[1:]} [{label.split(':')[0]}]"] += 1
        else:
            counts[f"{kind}: DIFFERENT"] += 1
            failures.append((label, context, want[:400], got[:400]))
    return counts, failures


def random_job(seed, exe):
    logging.disable(logging.CRITICAL)
    rng = random.Random(seed)
    batch = Batch()
    wild = seed % 10 == 9
    for _ in range(20):
        chars = gen.random_chars(rng, rng.choice([1, 2, 5, 20, 60, 150]), wild)
        for _ in range(4):
            maps = gen.map_kwargs(rng, rng.choice([612, 300.5, 90]), rng.choice([792, 200.25, 60]))
            if wild:  # the original would pad its layout until memory runs out
                maps.pop("layout", None)
            add_option_set(batch, chars, gen.word_kwargs(rng), maps)
        add_plain_ops(batch, chars, rng)
        for _ in range(10):
            add_number_ops(batch, rng)
    return check(batch, exe, f"{'wild' if wild else 'random'}:{seed}")


def place_request(page, obj):
    shift = [page.height, *page.mediabox[:2], page.initial_doctop]
    return "place " + " ".join(map(num, [*shift, *obj.bbox]))


def layout_chars(objs):
    for o in objs:
        if isinstance(o, pdfplumber.page.LTContainer):
            yield from layout_chars(o._objs)
        elif isinstance(o, pdfplumber.page.LTChar):
            yield o


def pdf_job(path, laparams, exe):
    warnings.simplefilter("ignore")
    logging.disable(logging.CRITICAL)
    rng, batch = random.Random(path.name), Batch()
    label = f"pdf:{path.name}:{laparams}"
    note = collections.Counter()
    try:
        with pdfplumber.open(path, laparams=laparams) as pdf:
            for page in pdf.pages[:12]:
                chars = page.chars
                note["pages"] += 1
                note["chars"] += len(chars)
                if not chars:
                    continue
                for obj, c in list(zip(layout_chars(page.layout._objs), chars, strict=True))[:400]:
                    placed = [c[k] for k in ["x0", "x1", "top", "bottom", "doctop"]]
                    batch.add(place_request(page, obj), lambda: " ".join(map(num, placed)), ("place",))
                size = {"layout_width": page.width, "layout_height": page.height}
                fixed = [({}, {}), ({}, {"layout": True, "layout_bbox": page.bbox, **size})]
                count = 12 if len(chars) < 4000 else 3
                for _ in range(count):
                    maps = gen.map_kwargs(rng, page.width, page.height)
                    fixed.append((gen.word_kwargs(rng), maps))
                for words, maps in fixed:
                    add_option_set(batch, chars, words, maps)
                add_plain_ops(batch, chars, rng)
    except Exception as e:
        note[f"unreadable by the original: {type(e).__name__}"] += 1
    counts, failures = check(batch, exe, label)
    return counts + note, failures


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("exe")
    parser.add_argument("--pdfs", type=pathlib.Path)
    parser.add_argument("--random", type=int, default=200, help="number of seeds")
    parser.add_argument("--jobs", type=int, default=6)
    args = parser.parse_args()

    total, failures = collections.Counter(), []
    with concurrent.futures.ProcessPoolExecutor(args.jobs) as pool:
        jobs = [pool.submit(random_job, seed, args.exe) for seed in range(args.random)]
        for path in sorted(args.pdfs.rglob("*.pdf")) if args.pdfs else []:
            jobs += [pool.submit(pdf_job, path, la, args.exe) for la in [None, {}]]
        for job in concurrent.futures.as_completed(jobs):
            counts, failed = job.result()
            total += counts
            failures += failed
    for name, count in sorted(total.items()):
        print(f"{count:8} {name}")
    for failure in failures[:8]:
        print("\nDIFF", *failure, sep="\n  ")
    print("FAILED" if failures else "OK", len(failures), "differences")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
