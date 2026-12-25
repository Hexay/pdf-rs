"""Differential test of pdf_core::pycompat and pdf_core::num against the running interpreter.

    cargo build --release -p pdf-core --example diff_pycompat
    .venv/Scripts/python.exe tests/diff/pycompat.py [--exe PATH] [--seed N] [--no-corpus]

Also run it under other CPython versions: sum() changed in 3.12 and in 3.14. repr(str) is compared
only when the interpreter's Unicode version is the one of the generated table.
"""

import argparse
import math
import random
import struct
import subprocess
import sys
import unicodedata
from collections import Counter

from paths import ROOT, example

MINOR = sys.version_info.minor
MAX_EXACT = 2**53


def bits(x):
    return struct.pack(">d", x).hex()


def enc(x):
    return f"i{x}" if isinstance(x, int) else f"f{bits(x)}"


def show(x):
    return "fnan" if x != x else enc(x)


def from_bits(n):
    return struct.unpack(">d", struct.pack(">Q", n))[0]


def float_or_error(b):
    try:
        return bits(float(b))
    except ValueError:
        return "ValueError"


class Cases:
    def __init__(self):
        self.requests, self.expected = [], []

    def add(self, request, expected):
        self.requests.append(request)
        self.expected.append(expected)

    def number(self, x):
        self.add(f"repr {enc(x)}", repr(x))
        for prec in (0, 1, 2, 3):
            self.add(f"fixed {prec} {enc(x)}", f"{x:.{prec}f}")
        if math.isfinite(x):
            self.add(f"round {enc(x)}", show(float(round(x))))

    def fixed(self, x, prec):
        self.add(f"fixed {prec} {enc(x)}", f"{x:.{prec}f}")

    def data(self, b):
        self.add(f"float {b.hex()}", float_or_error(b))
        self.add(f"bytes {b.hex()}", repr(b))

    def text(self, s):
        raw = s.encode("utf-8", "ignore")
        s = raw.decode("utf-8")
        self.add(f"strip {raw.hex()}", f"{str(s.isspace()).lower()} {s.strip().encode().hex()}")
        if unicodedata.unidata_version == table_version():
            self.add(f"str {raw.hex()}", repr(s).encode().hex())

    def sum(self, xs):
        total = sum(xs)
        big = isinstance(total, int) and abs(total) >= MAX_EXACT
        request = " ".join(["sum", str(MINOR), *map(enc, xs)])
        self.add(request, "Unsupported" if big else show(total))

    def arithmetic(self, a, b):
        pair = f"{enc(a)} {enc(b)}"
        results = {"min": min(a, b), "max": max(a, b), "neg": -a, "abs": abs(a)}
        if not (isinstance(a, int) and isinstance(b, int) and abs(a * b) >= MAX_EXACT):
            results |= {"add": a + b, "sub": a - b, "mul": a * b}
        if b != 0:
            results["div"] = a / b
        for op, result in results.items():
            self.add(f"{op} {pair}", show(result))
        order = (a < b, a <= b, a == b, a >= b, a > b)
        self.add(f"cmp {pair}", " ".join(str(o).lower() for o in order))

    def matrix(self, v):
        from pdfminer import utils

        m, n, p = tuple(v[:6]), tuple(v[6:]), tuple(v[6:8])
        out = [
            *utils.mult_matrix(m, n),
            *utils.translate_matrix(m, p),
            *utils.apply_matrix_pt(m, p),
            *utils.apply_matrix_norm(m, p),
            *utils.apply_matrix_rect(m, tuple(v[6:10])),
        ]
        self.add(" ".join(["matrix", *map(enc, v)]), " ".join(map(show, out)))


def table_version():
    source = (ROOT / "crates/pdf-core/src/pycompat/printable.rs").read_text(encoding="utf-8")
    return source.split('UNICODE_VERSION: &str = "')[1].split('"')[0]


SPECIAL = [0.0, -0.0, math.inf, -math.inf, math.nan, 5e-324, 1.7976931348623157e308, 1e16, 1e-4,
           9999999999999998.0, 9.999e-5, 1e22, 1e23, 0.5, 1.5, 2.5, -0.5, -0.3, 0.0005, 0.125,
           2.0**52, 2.0**53, 0.49999999999999994, 4503599627370497.5, 2.2250738585072014e-308]


def random_float(rng):
    kind = rng.randrange(7)
    if kind == 0:
        return from_bits(rng.getrandbits(64))
    if kind == 1:
        return rng.uniform(-1000, 1000)
    if kind == 2:
        return round(rng.uniform(-1000, 1000), rng.randrange(6))
    if kind == 3:  # exact ties when formatted
        return rng.randrange(-(10**6), 10**6) / 2 ** rng.randrange(1, 30)
    if kind == 4:
        return rng.uniform(-10, 10) * 10.0 ** rng.randrange(-25, 25)
    if kind == 5:
        return math.nextafter(rng.randrange(1, 10**5) / 1000, rng.choice([-math.inf, math.inf]))
    return rng.choice(SPECIAL)


def random_num(rng, int_bits=20):
    if rng.random() < 0.4:
        return rng.randrange(-(2**int_bits), 2**int_bits + 1)
    return random_float(rng)


def random_literal(rng):
    if rng.random() < 0.3:
        return bytes(rng.choice(b"0123456789.+-eE_ \t\x0b\x0c\x1c\x00infatyINFx\xa0")
                     for _ in range(rng.randrange(9)))
    digits = lambda n: "".join(rng.choice("0123456789") for _ in range(rng.randrange(n)))
    s = rng.choice(["", "", "-", "+"]) + digits(25) + rng.choice([".", ".", ""]) + digits(25)
    if rng.random() < 0.4:
        s += rng.choice("eE") + rng.choice(["", "-", "+"]) + digits(5)
    b = bytearray(rng.choice(["", " ", "\n\x0b"]).encode() + s.encode() + rng.choice([b"", b" ", b"\r\n"]))
    if rng.random() < 0.3:
        b.insert(rng.randrange(len(b) + 1), rng.choice(b"_._-e \x00\x855"))
    return bytes(b)


def halfway(rng):
    """A decimal exactly between two doubles, optionally nudged in a far digit."""
    from fractions import Fraction

    x = abs(rng.uniform(1, 2)) * 2.0 ** rng.randrange(-60, 60)
    mid = (Fraction(x) + Fraction(math.nextafter(x, math.inf))) / 2
    shift = mid.denominator.bit_length() - 1
    digits = str(mid.numerator * 5**shift).rjust(shift + 1, "0")
    text = digits[: len(digits) - shift] + "." + digits[len(digits) - shift :]
    return (text + rng.choice(["", "0" * 900, "0" * 900 + "1"])).encode()


def huge_literals():
    zeros = b"0" * 700_000
    yield b"0." + zeros + b"15e700001"
    yield b"-15" + zeros + b"e-700001"
    yield b"0." + zeros + b"15e700_001 "
    yield b"+0." + zeros + b"e700001"
    yield b"1" + zeros + b"1e-700330"
    yield b"9" * 700_000 + b".5E-699700"
    yield b"0." + zeros + b"15e99999999999999999999999"
    yield b"1" + zeros + b"e-99999999999999999999999"
    yield b"1" + zeros + b"e"
    yield b"9007199254740993" + zeros + b"1e-700001"
    yield b"9007199254740993" + zeros + b"0e-700001"


def add_random(cases, rng, scale):
    for x in SPECIAL:
        cases.number(x)
        cases.number(-x)
    for e in range(-1074, 1024):
        for x in (2.0**e, math.nextafter(2.0**e, 0), math.nextafter(2.0**e, math.inf)):
            cases.add(f"repr {enc(x)}", repr(x))
    for e in range(-323, 309):
        for m in ("1", "5", "9.5", "9.999999999999999", "1.7"):
            x = float(f"{m}e{e}") if e < 308 or m == "1" else 1e308
            cases.number(x)
    for e in range(54):
        for x in (2**e - 1, 2**e, 2**e + 1):
            for v in (x, -x):
                cases.add(f"check {v}", "Unsupported" if abs(v) >= MAX_EXACT else enc(v))
                if abs(v) < MAX_EXACT:
                    cases.number(v)
    for v in (2**63 - 1, -(2**63)):
        cases.add(f"check {v}", "Unsupported")
    for _ in range(100_000 * scale):
        cases.number(random_float(rng))
        cases.fixed(random_float(rng), rng.randrange(30))
        cases.data(random_literal(rng))
        cases.arithmetic(random_num(rng, 30), random_num(rng, 30))
    for _ in range(300):
        cases.fixed(random_float(rng), rng.choice([100, 1073, 1074, 1075, 1200, 70_000]))
        cases.data(halfway(rng))
    for b in huge_literals():
        cases.add(f"float {b.hex()}", float_or_error(b))
    for _ in range(20_000 * scale):
        cases.data(rng.randbytes(rng.randrange(12)))
        cases.text("".join(chr(rng.choice([rng.randrange(0x100), rng.randrange(0x3100),
                                          rng.randrange(0x110000), 32, 39, 34, 92, 0x1C, 0x3000]))
                           for _ in range(rng.randrange(10))))
    for _ in range(60_000 * scale):
        int_bits = rng.choice([4, 20, 32, 33, 52])
        small = rng.random() < 0.7
        ints_first = rng.choice([0, 0, 1, 3])
        xs = [rng.randrange(-(2**int_bits), 2**int_bits) for _ in range(ints_first)]
        for _ in range(rng.randrange(12)):
            if rng.random() < 0.3:
                xs.append(rng.randrange(-(2**int_bits), 2**int_bits))
            else:
                xs.append(rng.choice([rng.uniform(0, 800), rng.uniform(-1, 1) * 1e16])
                          if small else random_float(rng))
        cases.sum(xs)
    cases.sum([2**52] * 1500)
    cases.sum([2**52] * 2100 + [0.1, 0.2, 0.3])
    cases.sum([2**52, -(2**52)] * 1100 + [2**52] * 1)
    for code in range(0x110000):
        if not 0xD800 <= code < 0xE000:
            cases.text(chr(code))


def run(exe, cases):
    # `write` in one go would deadlock on a full stdout pipe; communicate does not.
    done = subprocess.run([exe], input="\n".join(cases.requests).encode(), capture_output=True)
    replies = done.stdout.decode().split("\n")[:-1]
    counts, bad = Counter(), []
    for i, (request, want) in enumerate(zip(cases.requests, cases.expected)):
        counts[request.split(" ", 1)[0]] += 1
        got = replies[i] if i < len(replies) else "<no reply>"
        if got != want:
            bad.append((request[:200], want[:200], got[:200]))
    print(f"Python {sys.version.split()[0]}, Unicode {unicodedata.unidata_version}")
    print(f"{len(cases.requests)} cases, {len(bad)} mismatches; {dict(counts)}")
    print(f"mismatches by op: {dict(Counter(b[0].split(' ', 1)[0] for b in bad))}")
    for request, want, got in bad[:15]:
        print(f"  {request}\n    want {want}\n    got  {got}")
    if done.returncode:
        print(done.stderr.decode()[-800:])
    return not bad and not done.returncode and len(replies) == len(cases.requests)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default=str(example("pycompat")))
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--scale", type=int, default=1)
    parser.add_argument("--no-corpus", action="store_true", help="skip everything needing pdfminer")
    args = parser.parse_args()
    rng = random.Random(args.seed)
    cases = Cases()
    add_random(cases, rng, args.scale)
    if not args.no_corpus:
        from pycompat_corpus import add_corpus

        for _ in range(30_000 * args.scale):
            cases.matrix([random_num(rng) for _ in range(12)])
        add_corpus(cases)
    sys.exit(0 if run(args.exe, cases) else 1)


if __name__ == "__main__":
    main()
