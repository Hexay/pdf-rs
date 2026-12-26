"""pdfminer_rs.pdfminer against pdfminer.high_level: results, exceptions, layout objects, bytes.

Usage: python tests/diff/pyminer.py [--mutations N] [--seed N] [--jobs N] PDF_OR_DIRECTORY...

Prints one line per difference and a summary with the native share and the fallback reasons.
The original breaks ties in group_textboxes by id(). A differing case is compared again with
id() replaced by creation order, the rule in docs/CONTRACT.md, and then counts as "id ties".
"""

import argparse
import io
import logging
import random
import re
import sys
import threading
from collections import Counter
from collections.abc import Iterator
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from concurrent.futures.process import BrokenProcessPool
from contextlib import contextmanager
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "python"), str(ROOT / "tests/pyminer")]

from canon import canon, difference  # noqa: E402
from pdfminer import high_level, layout  # noqa: E402
from pdfminer.layout import LAParams  # noqa: E402
from pdfminer.pdfdocument import PDFDocument, PDFPasswordIncorrect  # noqa: E402
from pdfminer.pdfparser import PDFParser  # noqa: E402

from pdfminer_rs import pdfminer as ours  # noqa: E402

LAPARAMS: dict[str, dict[str, Any]] = {
    "default": {},
    "no-flow": {"boxes_flow": None},
    "vertical": {"detect_vertical": True, "all_texts": True},
    "ints": {"char_margin": 3, "line_margin": 1, "word_margin": 0, "boxes_flow": -1},
}
SMALL = 400_000
TIMEOUT = 900
PASSWORDS = ("", "foo", "test", "usersecret")
# Figures around inline images are named after id(stream).
ADDRESS = re.compile(rb'(?<=<figure name=")\d{8,}(?=")')


def run_text(module: Any, data: bytes, **options: Any) -> Any:
    return module.extract_text(io.BytesIO(data), **options)


def run_pages(module: Any, data: bytes, **options: Any) -> Any:
    done = []
    try:
        for page in module.extract_pages(io.BytesIO(data), **options):
            done.append(canon(page))
    except Exception as e:
        return done, type(e).__name__, str(e)
    return done


def run_fp(module: Any, data: bytes, **options: Any) -> Any:
    out = io.BytesIO()
    try:
        module.extract_text_to_fp(io.BytesIO(data), out, **options)
    except Exception as e:
        return ADDRESS.sub(b"ID", out.getvalue()), type(e).__name__, str(e)
    return ADDRESS.sub(b"ID", out.getvalue())


def password_for(data: bytes) -> dict[str, str]:
    if b"/Encrypt" not in data:
        return {}
    for password in PASSWORDS:
        try:
            PDFDocument(PDFParser(io.BytesIO(data)), password)
        except PDFPasswordIncorrect:
            continue
        except Exception:
            break
        return {"password": password}
    return {}


def cases(data: bytes, mutated: bool) -> list[tuple[str, Any, dict[str, Any]]]:
    default = LAParams()
    out: list[tuple[str, Any, dict[str, Any]]] = [
        ("text", run_text, {}),
        ("pages", run_pages, {}),
        ("fp-plain", run_fp, {}),
    ]
    if mutated or len(data) > SMALL:
        return out
    out += [
        (f"pages {name}", run_pages, {"laparams": LAParams(**options)})
        for name, options in LAPARAMS.items()
        if options
    ]
    for kind in ("html", "xml", "hocr"):
        out.append((kind, run_fp, {"output_type": kind, "laparams": default}))
        out.append((f"{kind}-plain", run_fp, {"output_type": kind}))
    out.append(("html-exact", run_fp, {"output_type": "html", "laparams": default,
                                       "layoutmode": "exact", "scale": 2, "rotation": 90}))
    out.append(("text-some", run_text, {"page_numbers": [1, 3], "maxpages": 3, "caching": False}))
    return out


def outcome(run: Any, module: Any, data: bytes, options: dict[str, Any]) -> Any:
    try:
        return run(module, data, **options)
    except Exception as e:
        return type(e).__name__, str(e)


@contextmanager
def creation_order_ids() -> Iterator[None]:
    # Keeps the objects alive, so that no address is reused.
    known: dict[int, tuple[int, Any]] = {}
    original = layout.LTTextContainer.__init__

    def numbered(self: Any) -> None:
        known[id(self)] = (len(known), self)
        original(self)

    layout.LTTextContainer.__init__ = numbered  # type: ignore[method-assign]
    layout.id = lambda o: known[id(o)][0]  # type: ignore[attr-defined]
    try:
        yield
    finally:
        layout.LTTextContainer.__init__ = original  # type: ignore[method-assign]
        del layout.id  # type: ignore[attr-defined]


def compare(job: tuple[str, int | None]) -> "Result":
    logging.disable(logging.CRITICAL)
    path, seed = job
    data = Path(path).read_bytes()
    if seed is not None:
        data = mutate(data, random.Random(f"{Path(path).name}/{seed}"))
    ours.reset_stats()
    counts: Counter[str] = Counter()
    problems = []
    password = password_for(data)
    for name, run, options in cases(data, seed is not None):
        options.update(password)
        counts["cases"] += 1
        expected = outcome(run, high_level, data, options)
        found = difference(outcome(run, ours, data, options), expected)
        if found is None:
            continue
        with creation_order_ids():
            expected = outcome(run, high_level, data, options)
            found = difference(outcome(run, ours, data, options), expected)
        if found is None:
            counts["id ties"] += 1
            continue
        counts["different"] += 1
        problems.append(f"{path} seed={seed} {name}: {found}")
    stats = ours.stats()
    reasons = Counter(stats.pop("reasons"))
    counts.update(stats)
    return counts, reasons, problems


Result = tuple[Counter[str], Counter[str], list[str]]
WORKER = threading.local()


def isolated(job: tuple[str, int | None]) -> Result:
    """`compare` in this thread's own process, so a crash or hang is pinned to its input."""
    if getattr(WORKER, "pool", None) is None:
        WORKER.pool = ProcessPoolExecutor(1)
    try:
        return WORKER.pool.submit(compare, job).result(TIMEOUT)
    except (BrokenProcessPool, TimeoutError) as e:
        kind = "hangs" if isinstance(e, TimeoutError) else "crashes"
        for process in list(WORKER.pool._processes.values()):
            process.kill()
        WORKER.pool = None
        return Counter({kind: 1}), Counter(), [f"{job[0]} seed={job[1]} {kind}"]


def mutate(data: bytes, rng: random.Random) -> bytes:
    out = bytearray(data)
    for _ in range(rng.choice([1, 2, 5, 20])):
        at = rng.randrange(len(out) or 1)
        size = rng.choice([1, 1, 2, 8, 100])
        action = rng.randrange(4)
        if action == 0:
            out[at : at + 1] = bytes([rng.randrange(256)])
        elif action == 1:
            del out[at : at + size]
        elif action == 2:
            out[at:at] = out[max(0, at - size) : at]
        else:
            out[at : at + 1] = rng.choice([b"0", b"9", b"-", b" ", b"/", b"<<", b">>", b"]", b"("])
    return bytes(out)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", nargs="+")
    parser.add_argument("--mutations", type=int, default=0, help="mutated copies per small file")
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--jobs", type=int, default=8)
    args = parser.parse_args()

    files = [
        str(f)
        for p in map(Path, args.paths)
        for f in (sorted(p.rglob("*.pdf")) if p.is_dir() else [p])
    ]
    jobs: list[tuple[str, int | None]] = [(f, None) for f in files]
    small = [f for f in files if 0 < Path(f).stat().st_size < SMALL // 4]
    jobs += [(f, args.seed + i) for i in range(args.mutations) for f in small]

    counts: Counter[str] = Counter()
    reasons: Counter[str] = Counter()
    with ThreadPoolExecutor(args.jobs) as pool:
        for one, why, problems in pool.map(isolated, jobs):
            counts.update(one)
            reasons.update(why)
            for problem in problems:
                print(problem[:600], flush=True)
    print(f"{len(jobs)} documents", dict(counts))
    for reason, n in reasons.most_common(25):
        print(f"  {n:6} {reason}")
    return bool(counts["different"] or counts["crashes"])


if __name__ == "__main__":
    sys.exit(main())
