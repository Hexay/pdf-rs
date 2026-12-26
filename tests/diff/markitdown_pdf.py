"""markitdown's PdfConverter against pdfminer_rs.markitdown: same Markdown, or the same exception, also
with limits set just below, at and above what each file needs.

    python tests/diff/markitdown_pdf.py [--limits N] [--jobs N] FILE_OR_DIR...
"""

import argparse
import collections
import io
import logging
import os
import pathlib
import random
import sys
import time
from concurrent.futures import ProcessPoolExecutor
from typing import Any

# markitdown imports numpy, which otherwise reserves some 500 MB in every worker.
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

from markitdown import StreamInfo
from markitdown._pdf_limits import PdfLimits, pdf_context
from markitdown.converters import PdfConverter as Original
from pdfminer import layout

import pdfminer_rs.pdfplumber
from pdfminer_rs.markitdown import PdfConverter


def convert(converter: Any, data: bytes, limits: PdfLimits) -> tuple[Any, int]:
    with pdf_context(limits) as budget:
        try:
            info = StreamInfo(extension=".pdf")
            result: Any = converter.convert(io.BytesIO(data), info).markdown
        except Exception as e:
            result = (type(e).__name__, str(e))
            # pdf_context raises a recorded failure again on exit.
            budget.failure = None
        return result, budget.characters


def limits_near(r: random.Random, chars: int, output: int) -> PdfLimits:
    def near(n: int) -> int:
        return max(1, r.choice([n, n - 1, n + 1, n // 2, n // 2 + 1, r.randint(1, max(1, 2 * n)), r.randint(1, 50)]))

    names = r.sample(["max_chars_per_page", "max_total_chars", "max_output_chars"], r.choice([1, 1, 2, 3]))
    return PdfLimits(**{n: near(output if "output" in n else chars) for n in names})


def compare_file(job: tuple[str, int]) -> tuple[str, int, list[str], dict[str, Any]]:
    path, count = job
    logging.disable(logging.CRITICAL)
    known: dict[int, tuple[int, Any]] = {}
    # Creation order instead of addresses, see pyplumber.py.
    layout.id = lambda o: known.setdefault(id(o), (len(known), o))[0]
    pdfminer_rs.pdfplumber.reset_stats()
    data = pathlib.Path(path).read_bytes()
    r = random.Random(pathlib.Path(path).name)
    problems = []
    start = time.perf_counter()
    expected, chars = convert(Original(), data, PdfLimits())
    if time.perf_counter() - start > 20:
        count = min(count, 3)
    got, got_chars = convert(PdfConverter(), data, PdfLimits())
    if (got, got_chars) != (expected, chars):
        problems.append(f"{chars} vs {got_chars} chars\n   {expected!r:.500}\n   {got!r:.500}")
    for _ in range(count):
        limits = limits_near(r, chars, len(expected) if isinstance(expected, str) else 10)
        a, a_chars = convert(Original(), data, limits)
        b, b_chars = convert(PdfConverter(), data, limits)
        if a != b or (isinstance(a, str) and a_chars != b_chars):
            problems.append(f"{limits} ({chars} chars, {a_chars} vs {b_chars})\n   {a!r:.300}\n   {b!r:.300}")
    return path, count + 1, problems, pdfminer_rs.pdfplumber.stats()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("paths", nargs="+", type=pathlib.Path)
    parser.add_argument("--limits", type=int, default=8)
    parser.add_argument("--jobs", type=int, default=6)
    args = parser.parse_args()
    files = [f for p in args.paths for f in (sorted(p.rglob("*.pdf")) if p.is_dir() else [p])]
    checks = failures = 0
    reasons: collections.Counter[str] = collections.Counter()
    with ProcessPoolExecutor(args.jobs) as pool:
        for path, n, problems, stats in pool.map(
            compare_file, [(str(f), args.limits) for f in files]
        ):
            checks += n
            failures += len(problems)
            reasons.update(stats["reasons"])
            for problem in problems:
                print(f"FAIL {path}: {problem}", flush=True)
    print(f"{len(files)} files, {checks} conversions, {failures} failures")
    print("declined:", reasons.most_common(20))
    return bool(failures)


if __name__ == "__main__":
    sys.exit(main())
