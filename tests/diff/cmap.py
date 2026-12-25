"""Differential test of pdf_core::cmap against pdfminer.cmapdb.

.venv/Scripts/python.exe tests/diff/cmap.py [--count N] [--seed S] [--lexer] [--bench]

Unsupported answers are only accepted for the reasons in `may_be_unsupported`, and are counted.
"""

import argparse
import collections
import io
import itertools
import logging
import os
import random
import re
import subprocess
import sys
import time
from pathlib import Path

import pdfminer
from pdfminer import cmapdb
from pdfminer.encodingdb import name2unicode
from pdfminer.pdfexceptions import PDFKeyError

sys.path.insert(0, str(Path(__file__).parent))
from cmap_inputs import cmap_program, corpus_cmaps, damage, name_variants, random_file_cmap  # noqa: E402
from paths import UPSTREAM, example  # noqa: E402

MAPS = sorted(p.name[:-8] for p in (Path(pdfminer.__file__).parent / "cmap").glob("*.json.gz"))
# Every glyph name the original looked up; sent to the binary, whose own glyph list is not under test.
glyphs: dict[str, str] = {}


def recording_name2unicode(name: str) -> str:
    try:
        glyphs[name] = name2unicode(name)
    except (KeyError, ValueError) as e:
        # `font::data::name2unicode` returns None for both.
        raise PDFKeyError from e
    return glyphs[name]


cmapdb.name2unicode = recording_name2unicode


def text(entries) -> str:
    # A cid of True is the int 1.
    rows = (f" {int(k)}:" + "".join(f"{ord(c):x}," for c in v) for k, v in entries)
    return "M" + "".join(rows)


def decoded(cmap, code: bytes) -> str:
    return f"V{int(cmap.is_vertical())}" + "".join(f" {cid}" for cid in cmap.decode(code))


class TooSlow(Exception):
    pass


class Bounded:
    """Stops ranges the original would need minutes to years for."""

    added = 0
    limit = 100_000

    def add_cid2unichr(self, cid, code):
        self.added += 1
        if self.added > Bounded.limit:
            raise TooSlow
        super().add_cid2unichr(cid, code)


class BoundedMap(Bounded, cmapdb.FileUnicodeMap):
    pass


class BoundedFileCMap(Bounded, cmapdb.FileCMap):
    pass


def expected(request: tuple) -> str:
    command, *args = request
    try:
        if command == "D":
            return decoded(cmapdb.CMapDB.get_cmap(args[0]), args[1])
        if command == "U":
            return text(sorted(cmapdb.CMapDB.get_unicode_map(args[0], bool(args[1])).cid2unichr.items()))
        if command == "T":
            cmap = BoundedMap()
            cmapdb.CMapParser(cmap, io.BytesIO(args[0])).run()
            return text(sorted(cmap.cid2unichr.items()))
        if command == "F":
            cmap = BoundedFileCMap()
            cmapdb.CMapParser(cmap, io.BytesIO(args[0])).run()
            return decoded(cmap, args[1])
        if command == "A":
            cmap = cmapdb.FileCMap()
            for code, cid in args[0]:
                cmap.add_code2cid(code, cid)
            return decoded(cmap, args[1])
        if command == "I":
            return text([(args[0], cmapdb.IdentityUnicodeMap().get_unichr(args[0]))])
        return decoded(cmapdb.CMap(), b"\0A\0B")
    except cmapdb.CMapDB.CMapNotFound:
        return "NF"
    except TooSlow:
        return "SLOW"
    except Exception as e:
        kind = type(e)
        name = "struct.error" if kind.__module__ == "struct" else kind.__name__
        return f"RAISES {name}"


def encode(request: tuple) -> str:
    fields = [request[0]]
    for arg in request[1:]:
        if isinstance(arg, str):
            arg = arg.encode()
        elif isinstance(arg, list):
            arg = "".join(f"{code.encode().hex()}={cid}," for code, cid in arg)
            fields.append(arg)
            continue
        fields.append(arg.hex() if isinstance(arg, bytes) else str(int(arg)))
    return "\t".join(fields)


def may_be_unsupported(request: tuple, reason: str, want: str) -> bool:
    if reason == "lone surrogate from chr()":
        return request[0] == "I" and 0xD800 <= request[1] <= 0xDFFF or request[0] == "T"
    if reason == "cmap name depends on the file system":
        name = request[1]
        if isinstance(name, bytes):  # reached through usecmap
            return True
        file = ("to-unicode-" * (request[0] == "U") + name).replace("\0", "")
        return bool(re.search(r"[/\\:]", name)) or file.lower() in map(str.lower, MAPS)
    if reason in ("big int", "int beyond i64"):  # tokenizer.rs, parser::Lexer
        return re.search(rb"\d{19}", request[1]) is not None
    if reason in ("huge cmap range", "cmap range with huge codes", "cid beyond i64"):
        return request[0] in "TF"
    return reason == "deeply nested cmap"


def same(got: str, want: str) -> bool:
    if got == want:
        return True
    # cids beyond i64 cannot be looked up and are not stored.
    if got.startswith("M") and want.startswith("M"):
        kept = [e for e in want.split()[1:] if int(e.split(":")[0]) < 2**63 - 1]
        return got.split()[1:] == kept
    return False


def run_binary(binary: Path, requests: list, flags: list, env=None) -> list[str]:
    names = [("N", name, text) for name, text in glyphs.items()]
    lines = "\n".join(map(encode, [*names, *requests])) + "\n"
    done = subprocess.run([binary, *flags], input=lines, capture_output=True, text=True, env=env)
    if done.returncode:
        sys.exit(done.stderr[-2000:])
    return done.stdout.splitlines()


def compare(title: str, binary: Path, requests: list, flags: list) -> int:
    began = time.perf_counter()
    wanted = [expected(request) for request in requests]
    answers = run_binary(binary, requests, flags)
    assert len(answers) == len(requests)
    tally, failures = collections.Counter(), []
    for request, got, want in zip(requests, answers, wanted):
        if got.startswith("UNSUPPORTED "):
            reason = got.removeprefix("UNSUPPORTED ")
            ok = may_be_unsupported(request, reason, want)
            tally[got] += 1
        else:
            if want == "SLOW" and got != "RAISES struct.error":
                Bounded.limit = 5_000_000
                want = expected(request)
                Bounded.limit = 100_000
            # Only a range that ends in struct.error may go undecided.
            ok = same(got, want) or (got, want) == ("RAISES struct.error", "SLOW")
            tally[want if want.startswith(("RAISES", "NF", "SLOW")) else "values"] += 1
        if not ok:
            failures.append((request, got, want))
    print(f"{title}: {len(requests)} compared, {len(failures)} different; {dict(tally)}, "
          f"{time.perf_counter() - began:.0f} s", flush=True)
    for request, got, want in failures[:5]:
        print("  request", repr(request)[:600], "\n  rust  ", got[:300], "\n  python", want[:300])
    return len(failures)


def leaves(node: dict, prefix: bytes = b""):
    for byte, value in node.items():
        if isinstance(value, dict):
            yield from leaves(value, prefix + bytes([byte]))
        else:
            yield prefix + bytes([byte])


def database_requests(rng: random.Random) -> list:
    pairs = b"".join(bytes(p) for p in itertools.product(range(256), repeat=2))
    requests = [("U", n.removeprefix("to-unicode-"), v) for n in MAPS if n.startswith("to-") for v in (0, 1)]
    for name in MAPS:
        if name.startswith("to-unicode-"):
            requests.append(("D", name, b"ab"))
            continue
        requests.append(("U", "x/../" + name, 0))
        codes = list(leaves(cmapdb.CMapDB.get_cmap(name).code2cid))
        rng.shuffle(codes)
        requests.append(("D", name, b"".join(codes)))
        requests.append(("D", name, pairs))
        cut = (c[: rng.randint(1, len(c))] + rng.randbytes(rng.randint(0, 1)) for c in codes)
        requests.append(("D", name, b"".join(cut)))
        requests.append(("D", name, rng.randbytes(20_000)))
    for name in ("Identity-H", "Identity-V", "OneByteIdentityH", "OneByteIdentityV"):
        requests += [("D", name, rng.randbytes(n)) for n in (0, 1, 2, 3, 501)]
    requests += [("I", c) for c in (0, 65, 2**31, -(2**31) - 1, 2**31 - 1, 0xD7FF, 0xD800, 0xDFFF, 0xE000, 0x10FFFF, 0x110000, -1)]
    return [*requests, ("E",)]


def check_external_path(binary: Path) -> int:
    requests = [("D", "H", b"!!"), ("D", "nope", b""), ("U", "Adobe-GB1", 0), ("D", "Identity-H", b"\0A")]
    bad = 0
    for value in ("", "C:/nowhere"):
        answers = run_binary(binary, requests, [], {**os.environ, "CMAP_PATH": value})
        want = ["UNSUPPORTED external cmap directory"] * 3 + ["V0 65"]
        # An empty variable cannot exist in a Windows environment.
        if value and answers != want:
            print("CMAP_PATH:", answers)
            bad += 1
    print(f"CMAP_PATH: {bad} different")
    return bad


def bench(binary: Path, corpus: list[bytes], flags: list) -> None:
    rounds = 200
    rust = [float(x) for x in run_binary(binary, [("T", c) for c in corpus], ["--bench", str(rounds), *flags])]
    start = time.perf_counter()
    for data in corpus:
        expected(("T", data))
    python = time.perf_counter() - start
    size = sum(map(len, corpus))
    print(f"{len(corpus)} maps, {size} bytes: rust {sum(rust) * 1e3:.3f} ms, python {python * 1e3:.1f} ms")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--count", type=int, default=40_000)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--lexer", action="store_true")
    parser.add_argument("--bench", action="store_true")
    parser.add_argument("--binary", type=Path, default=example("cmap"))
    options = parser.parse_args()
    flags = ["--lexer"] if options.lexer else []
    rng = random.Random(options.seed)
    logging.disable()
    assert "CMAP_PATH" not in os.environ

    corpus = corpus_cmaps(UPSTREAM)
    if options.bench:
        bench(options.binary, corpus, flags)
        return 0
    probes = [b"".join(bytes([rng.randrange(256)]) for _ in range(300)) for _ in range(8)]
    n = options.count
    groups = {
        "database": database_requests(rng),
        "names": [("D", v, b"!!0!\x81\x40") for v in name_variants(rng, MAPS, n // 4)]
        + [("U", v, rng.randint(0, 1)) for v in name_variants(rng, MAPS, n // 40)],
        "add_code2cid": [random_file_cmap(rng) for _ in range(n // 4)],
        "corpus": [("T", c) for c in corpus],
        "corpus damaged": [("T", damage(rng, rng.choice(corpus))) for _ in range(n // 4)],
        "generated": [("T", cmap_program(rng, MAPS)) for _ in range(n)],
        "generated damaged": [("T", damage(rng, cmap_program(rng, MAPS))) for _ in range(n)],
        "FileCMap": [("F", cmap_program(rng, MAPS), rng.choice(probes)) for _ in range(n // 10)],
    }
    failed = sum(compare(title, options.binary, reqs, flags) for title, reqs in groups.items())
    failed += check_external_path(options.binary)
    print("FAILED" if failed else "OK")
    return failed > 0


if __name__ == "__main__":
    sys.exit(main())
