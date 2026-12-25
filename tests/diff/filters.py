"""Compares pdf_core::filters with pdfminer.six on the same inputs.

cargo build --release -p pdf-core --example diff_filters
.venv/Scripts/python.exe tests/diff/filters.py [--count N] [--seed S] [--mutations N] [--bench N]
"""

import argparse
import collections
import logging
import multiprocessing
import random
import subprocess
import sys
import tempfile

from pdfminer import utils
from pdfminer.ascii85 import ascii85decode, asciihexdecode
from pdfminer.ccitt import ccittfaxdecode
from pdfminer.lzw import lzwdecode
from pdfminer.pdftypes import PDFStream
from pdfminer.psparser import LIT
from pdfminer.runlength import rldecode

import inputs_ccitt
import inputs_common
import inputs_flate
import inputs_real
import inputs_simple
from paths import UPSTREAM, example

BINARY = example("filters")
MUTATION_LIMIT = 20_000
WORKERS = 8

GENERATORS = {
    "flate": inputs_flate.flate_case,
    "ascii85": inputs_simple.ascii85_case,
    "asciihex": inputs_simple.asciihex_case,
    "runlength": inputs_simple.runlength_case,
    "lzw": inputs_simple.lzw_case,
    "ccitt": inputs_ccitt.ccitt_case,
    "predictor": inputs_simple.predictor_case,
}


def flate(data):
    return PDFStream({"Filter": LIT("FlateDecode")}, data).get_data()


def ccitt(k, columns, align, black, data):
    params = {"K": k, "Columns": columns, "EncodedByteAlign": align, "BlackIs1": black}
    return ccittfaxdecode(data, params)


REFERENCE = {
    "flate": flate,
    "lzw": lzwdecode,
    "ascii85": ascii85decode,
    "asciihex": asciihexdecode,
    "runlength": rldecode,
    "ccitt": ccitt,
    "tiff": utils.apply_tiff_predictor,
    "png": lambda *args: utils.apply_png_predictor(12, *args),
}


def reference(case):
    name, args, data = case
    try:
        return "ok " + REFERENCE[name](*args, data).hex()
    except Exception as e:
        return f"raises {type(e).__name__}"


def random_cases(count, seed):
    for name, generate in GENERATORS.items():
        rng = random.Random(f"{seed}-{name}")
        for _ in range(count):
            yield generate(rng)


def mutated_cases(real, count, seed):
    rng = random.Random(f"{seed}-real")
    for name, args, data in real:
        if len(data) > MUTATION_LIMIT:
            continue
        for _ in range(count):
            mutated = inputs_common.mutate(rng, data)
            if name == "flate" and rng.random() < 0.5:
                mutated = inputs_flate.cut_at_error(rng, mutated)
            yield name, args, mutated


def write_requests(cases, file):
    for name, args, data in cases:
        file.write(" ".join([name, *map(str, args), data.hex()]) + "\n")
    file.seek(0)


def native(cases, *options):
    with tempfile.TemporaryFile("w+", newline="\n") as requests:
        write_requests(cases, requests)
        return subprocess.run(
            [BINARY, *options], stdin=requests, stdout=subprocess.PIPE, text=True, check=True
        ).stdout.splitlines()


def compare(label, cases, pool):
    expected = pool.map(reference, cases, chunksize=32)
    actual = native(cases)
    assert len(expected) == len(actual) == len(cases)
    tally = collections.defaultdict(collections.Counter)
    failures = []
    for case, want, got in zip(cases, expected, actual):
        kind = "unsupported" if got.startswith("unsupported") else want.partition(" ")[0]
        kind = "empty" if want == "ok " else kind
        if want != got and kind != "unsupported":
            kind = "DIFFERENT"
            failures.append((case, want, got))
        tally[case[0]][kind if kind != "raises" else want] += 1
    print(f"{label}: {len(cases)} cases, {len(failures)} differences")
    for name, counts in sorted(tally.items()):
        print(f"  {name:10}", dict(counts))
    for (name, args, data), want, got in failures[:5]:
        print(f"  {name} {args} {data.hex()[:400]}\n    want {want[:200]}\n    got  {got[:200]}")
    return len(failures)


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--count", type=int, default=5000, help="random cases per generator")
    options.add_argument("--mutations", type=int, default=2, help="mutations per real input")
    options.add_argument("--seed", default="0")
    options.add_argument("--bench", metavar="ROUNDS", help="only time the real inputs")
    options = options.parse_args()
    with multiprocessing.Pool(WORKERS, logging.disable) as pool:
        paths = inputs_real.pdf_paths(UPSTREAM)
        recorded = pool.map(inputs_real.record, paths, chunksize=1)
        real = list(dict.fromkeys(case for cases in recorded for case in cases))
        if options.bench:
            native(real, "--bench", options.bench)
            return 0
        print(f"{len(paths)} PDFs")
        failed = compare("real", real, pool)
        mutated = list(mutated_cases(real, options.mutations, options.seed))
        failed += compare("mutated real", mutated, pool)
        failed += compare("random", list(random_cases(options.count, options.seed)), pool)
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main())
