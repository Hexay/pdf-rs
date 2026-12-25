"""Differential test of pdf_core::interp against pdfminer's PDFPageInterpreter.

usage: interp.py [--random N] [--seed S] [--pages N] [--pdfs DIR] [--release]
Runs pages of every PDF below DIR and N random scripts through both, and compares device events.
"""

import argparse
import collections
import logging
import random
import subprocess
import sys
from pathlib import Path

from interp_random import FakeFont, Generator, ScriptParser, nested_forms
from interp_record import NotEncodable, ORIGINAL_PARSER, Session
from paths import ROOT, UPSTREAM, example
from pdfminer import pdfinterp
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser

FONT_CLASSES = ("PDFType1Font", "PDFTrueTypeFont", "PDFType3Font", "PDFCIDFont")


def pdf_cases(folder, max_pages, skipped):
    for path in sorted(folder.rglob("*.pdf")):
        try:
            with path.open("rb") as fp:
                document = PDFDocument(PDFParser(fp))
                for number, page in enumerate(PDFPage.create_pages(document)):
                    if number == max_pages:
                        break
                    session = Session(ORIGINAL_PARSER)
                    try:
                        yield f"{path.name} p{number}", *session.run(
                            page.resources, page.contents, page=page
                        )
                    except NotEncodable as e:
                        skipped[f"not encodable: {e}"] += 1
        except Exception as e:
            skipped[f"unreadable PDF: {type(e).__name__}"] += 1


def random_cases(count, seed, skipped):
    saved = {name: getattr(pdfinterp, name) for name in FONT_CLASSES}
    for name in FONT_CLASSES:
        setattr(pdfinterp, name, FakeFont)
    try:
        for i in range(count + 2):
            rng = random.Random(f"{seed}/{i}")
            generator = Generator(rng)
            case = nested_forms(generator, 90 + 30 * (i - count)) if i >= count else generator.case()
            resources, contents, page, ctm = case
            scripts = generator.scripts
            session = Session(lambda streams: ScriptParser(streams, scripts), rng.random() < 0.8)
            try:
                yield f"random {seed}/{i}", *session.run(resources, contents, page=page, ctm=ctm)
            except NotEncodable as e:
                skipped[f"not encodable: {e}"] += 1
    finally:
        for name, cls in saved.items():
            setattr(pdfinterp, name, cls)


def first_difference(expected, actual):
    pairs = zip(expected.split("|"), actual.split("|"), strict=False)
    for i, (e, a) in enumerate(pairs):
        if e != a:
            return f"event {i}\n    python {e[:300]}\n    rust   {a[:300]}"
    return f"length\n    python ...{expected[-200:]}\n    rust   ...{actual[-200:]}"


def compare(title, cases, binary):
    names, lines, expected = [], [], []
    for name, line, result in cases:
        names.append(name)
        lines.append(line)
        expected.append(result)
    data = "\n".join(lines) + "\n"
    run = subprocess.run([binary], input=data, capture_output=True, text=True, encoding="utf-8")
    actual = run.stdout.split("\n")[: len(names)]
    outcome, reasons, failures = collections.Counter(), collections.Counter(), []
    if run.returncode:
        failures.append(f"exit code {run.returncode}: {run.stderr[-600:]}")
    if len(actual) != len(names):
        failures.append(f"{len(actual)} results for {len(names)} cases")
    for name, e, a in zip(names, expected, actual, strict=False):
        if a.startswith("=unsupported"):
            outcome["unsupported, original " + ("raises" if e.startswith("=") else "ok")] += 1
            reasons[a] += 1
        elif e == a:
            outcome["same exception" if e.startswith("=") else "identical"] += 1
        elif e.startswith("=raises") and a.startswith("=raises"):
            outcome["both raise, other class"] += 1
            reasons[f"{e} / {a}"] += 1
        else:
            failures.append(f"{name}: {first_difference(e, a)}")
    events = sum(e.count("|") for e in expected)
    print(f"{title}: {len(names)} cases, {events} events, {dict(outcome)}, {len(failures)} FAILED")
    for reason, n in reasons.most_common(12):
        print(f"    {n:6} {reason}")
    for failure in failures[:8]:
        print("  FAIL", failure)
    return len(failures)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--random", type=int, default=20000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--pages", type=int, default=15)
    parser.add_argument("--pdfs", type=Path, default=UPSTREAM)
    parser.add_argument("--release", action="store_true")
    args = parser.parse_args()
    logging.disable(logging.CRITICAL)
    sys.stdout.reconfigure(encoding="utf-8")

    build = ["cargo", "build", "-j2", "-q", "-p", "pdf-core", "--example", "diff_interp"]
    build += ["--manifest-path", str(ROOT / "Cargo.toml")] + ["--release"] * args.release
    subprocess.run(build, check=True)
    profile = "release" if args.release else "debug"
    binary = example("interp", profile)

    failed = 0
    skipped = collections.Counter()
    if args.random:
        failed += compare("random", random_cases(args.random, args.seed, skipped), binary)
    if args.pages:
        failed += compare("pdf pages", pdf_cases(args.pdfs, args.pages, skipped), binary)
    print("skipped:", dict(skipped))
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
