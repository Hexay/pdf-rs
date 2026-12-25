"""Differential test of font::data against pdfminer.six.

Usage: .venv/Scripts/python.exe tests/diff/fontdata.py <diff_fontdata binary> [pdf directory]

One tab-separated request per line, text as hex UTF-8:
  N name | E base-encoding differences | M basefont | W basefont text
"""

import contextlib
import logging
import random
import struct
import subprocess
import sys
from collections import Counter
from pathlib import Path

from paths import UPSTREAM
from pdfminer import cmapdb, encodingdb, pdffont
from pdfminer.encodingdb import EncodingDB, name2unicode
from pdfminer.fontmetrics import FONT_METRICS
from pdfminer.glyphlist import glyphname2unicode
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfinterp import PDFResourceManager
from pdfminer.pdfparser import PDFParser
from pdfminer.psparser import LIT, PSLiteral

RNG = random.Random(20260107)
GLYPHS = list(glyphname2unicode)
ENCODINGS = [*EncodingDB.encodings, "MacExpertEncoding", "Identity-H", "", "standardencoding"]


def hx(s):
    return s.encode("utf-8").hex()


def num(x):
    assert type(x) in (int, float)
    return ("i" if type(x) is int else "f") + struct.pack(">d", x).hex()


# ---- expected answers, from the original


def expect_name(name):
    try:
        return hx(name2unicode(name))
    except KeyError:
        return "KeyError"
    except ValueError:
        return "ValueError"


def expect_encoding(base, diff):
    table = EncodingDB.get_encoding(base, diff)
    return "".join(f"{c}:{hx(table[c])} " for c in range(256) if c in table)


def expect_metrics(font):
    try:
        props, widths = pdffont.FontMetricsDB.get_metrics(font)
    except KeyError:
        return "KeyError"
    nums = [props.get("Ascent", 0), props.get("Descent", 0), *props["FontBBox"]]
    cells = [f"{ord(c):x}={num(w)}" for c, w in sorted(widths.items())]
    return " ".join([props["FontName"], *map(num, nums), *cells])


def expect_width(font, text):
    w = FONT_METRICS[font][1].get(text)
    return "None" if w is None else num(w)


def token(x):
    if isinstance(x, bool):
        return "t" if x else "f"
    if isinstance(x, int):
        return f"i{x}"
    if isinstance(x, float):
        return f"r{x!r}"
    if isinstance(x, PSLiteral):
        return "n" + hx(x.name) if isinstance(x.name, str) else "b" + x.name.hex()
    if isinstance(x, bytes):
        return "s" + x.hex()
    return "0"


# ---- inputs


def real_inputs(root):
    """Record every call the original makes while loading the fonts of real PDFs."""
    names, encodings, fonts, stats = set(), {}, set(), Counter()
    get_encoding, get_metrics = EncodingDB.get_encoding, pdffont.FontMetricsDB.get_metrics

    def spy_name(name):
        if isinstance(name, str):
            names.add(name)
        return name2unicode(name)

    def spy_encoding(name, diff=None):
        diff = list(diff or [])
        encodings[name, tuple(map(token, diff))] = diff
        return get_encoding(name, diff)

    def spy_metrics(name):
        fonts.add(name)
        return get_metrics(name)

    for module in (cmapdb, encodingdb, pdffont):
        module.name2unicode = spy_name
    pdffont.EncodingDB = type("Spy", (), {"get_encoding": staticmethod(spy_encoding)})
    pdffont.FontMetricsDB = type("Spy", (), {"get_metrics": staticmethod(spy_metrics)})
    try:
        for path in sorted(Path(root).rglob("*.pdf")):
            with open(path, "rb") as fp:
                try:
                    doc = PDFDocument(PDFParser(fp))
                    ids = {i for xref in doc.xrefs for i in xref.get_objids()}
                except Exception:
                    stats["unreadable pdfs"] += 1
                    continue
                stats["pdfs"] += 1
                for objid in sorted(ids):
                    with contextlib.suppress(Exception):
                        obj = doc.getobj(objid)
                        if isinstance(obj, dict) and obj.get("Type") is LIT("Font"):
                            stats["fonts"] += 1
                            PDFResourceManager().get_font(None, obj)
    finally:
        for module in (cmapdb, encodingdb, pdffont):
            module.name2unicode = name2unicode
        pdffont.EncodingDB.get_encoding = get_encoding
        pdffont.FontMetricsDB.get_metrics = get_metrics
    return names, encodings, fonts, stats


INT_PIECES = list("0123456789abcdefABCDEFxXuni gG+-\t\n\v\f\r\x00\x1c\x1f\x7f") + [
    "0x", "0X", "D8", "dF", "10FF", "11", "\x85", "\xa0", "\u2003", "\u3000", "\u200b", "\ufeff",
    "\xb2", "\u0660", "\u0669", "\u066a", "\u0967", "\uff10", "\uff19", "\uff21", "\u0661", "\u4e00",
    "\U0001d7ce", "\U0001d7ff", "\U0001d7cd", "\U0001fbf9", "\U00011f50", "\U0001e4f9", "\U0010ffff",
]  # fmt: skip


def mutate(name):
    chars = list(name)
    for _ in range(RNG.randint(1, 2)):
        i = RNG.randint(0, len(chars))
        op = RNG.randrange(4)
        if op == 0 and i < len(chars):
            del chars[i]
        elif op == 1:
            chars.insert(i, RNG.choice(INT_PIECES + [".", "_", "u", "uni"]))
        elif op == 2 and i < len(chars):
            chars[i] = RNG.choice("abcXYZ019._")
        else:
            chars = [*chars, *chars[i:]]
    return "".join(chars)


def random_component():
    kind = RNG.randrange(6)
    if kind == 0:
        return RNG.choice(GLYPHS)
    if kind == 1:
        return "uni" + "".join(f"{RNG.randrange(1 << 16):04X}" for _ in range(RNG.randint(0, 4)))
    if kind == 2:
        return f"u{RNG.randrange(0x120000):0{RNG.randint(1, 8)}x}"
    if kind == 3:
        size = RNG.choice([0, 1, 2, 3, 4, 4, 4, 5, 6, 7, 8, 8, 12])
        head = RNG.choice(["0", "1", "a", "D", ""])
        body = "".join(RNG.choice(INT_PIECES) for _ in range(size))
        return RNG.choice(["uni", "u", "uu", "un"]) + head + body
    if kind == 4:
        return mutate(RNG.choice(GLYPHS))
    return "".join(RNG.choice("uni0aF._ g\xe9") for _ in range(RNG.randint(0, 9)))


def names_to_test():
    yield from GLYPHS
    for i in range(1 << 16):
        yield f"uni{i:04X}"
        yield f"u{i:04x}"
    for i in range(0x10000, 0x120000, 7):
        yield f"u{i:X}"
    for i in range(0x10FFF0, 0x110010):
        yield f"u{i:06X}"
    # Every BMP character, and all the Unicode digit blocks, as int() input.
    for i in [*range(0xD800), *range(0xE000, 0x20000)]:
        yield f"uni123{chr(i)}"
        yield f"u123{chr(i)}4"
    for g in GLYPHS:
        yield f"{g}.alt"
        yield f"{g}_{RNG.choice(GLYPHS)}"
        yield f"{g}_{RNG.choice(GLYPHS)}.sc_{RNG.choice(GLYPHS)}"
        yield from (mutate(g) for _ in range(5))
        yield from (g.upper(), g.lower(), g[:-1], f"u{g}", f"uni{g}", f"_{g}", f"{g}_", f".{g}")
    for _ in range(300_000):
        yield RNG.choice("_____.").join(random_component() for _ in range(RNG.randint(1, 4)))
    yield "uni" + "0041" * 20_000
    yield "A_" * 20_000 + "B"
    yield "u" * 50_000


def random_diff():
    out = []
    for _ in range(RNG.randint(0, 40)):
        r = RNG.random()
        if r < 0.2:
            out.append(RNG.choice([RNG.randrange(256), RNG.randrange(-5, 300), (1 << 62), -(1 << 62)]))
        elif r < 0.75:
            out.append(LIT(RNG.choice(GLYPHS)))
        elif r < 0.9:
            out.append(LIT(random_component()))
        else:
            out.append(RNG.choice([True, False, 65.0, 3.7, b"A", None, LIT(b"A"), LIT(b"\xff\xfe")]))
    return out


def requests(pdf_root):
    names, encodings, fonts, stats = real_inputs(pdf_root)
    print(f"real: {dict(stats)}, {len(names)} names, {len(encodings)} encodings, {len(fonts)} fonts")
    for n in sorted(names):
        yield "real name", f"N\t{hx(n)}", expect_name(n)
    for (base, tokens), diff in encodings.items():
        yield "real encoding", f"E\t{hx(base)}\t{' '.join(tokens)}", expect_encoding(base, diff)
    for f in sorted(fonts):
        yield "real metrics", f"M\t{hx(f)}", expect_metrics(f)

    for n in names_to_test():
        yield "name", f"N\t{hx(n)}", expect_name(n)
    for base in ENCODINGS:
        yield "encoding", f"E\t{hx(base)}\t", expect_encoding(base, [])
    for _ in range(20_000):
        base, diff = RNG.choice(ENCODINGS), random_diff()
        yield "encoding", f"E\t{hx(base)}\t{' '.join(map(token, diff))}", expect_encoding(base, diff)
    for font in FONT_METRICS:
        for f in (font, font.lower(), font + " ", font[:-1], font.replace(",", "-"), f"ABCDEF+{font}"):
            yield "metrics", f"M\t{hx(f)}", expect_metrics(f)
        texts = {chr(c) for c in range(0x600)} | set(glyphname2unicode.values()) | {"", "AB", "fi"}
        for t in sorted(texts):
            yield "width", f"W\t{hx(font)}\t{hx(t)}", expect_width(font, t)


def main():
    logging.disable(logging.CRITICAL)
    cases = list(requests(sys.argv[2] if len(sys.argv) > 2 else UPSTREAM))
    stdin = "".join(f"{line}\n" for _, line, _ in cases)
    run = subprocess.run([sys.argv[1]], input=stdin.encode(), capture_output=True, check=False)
    got = run.stdout.decode().splitlines()
    if run.returncode or len(got) != len(cases):
        sys.exit(f"binary failed after {len(got)} of {len(cases)}: {run.stderr.decode()[-2000:]}")

    failures = [(k, q, want, g) for (k, q, want), g in zip(cases, got) if want != g]
    print("cases:", dict(Counter(k for k, _, _ in cases)))
    errors = Counter(w for _, _, w in cases if w in ("KeyError", "ValueError"))
    print("expected errors among them:", dict(errors))
    for failure in failures[:20]:
        print("DIFF", *(str(x)[:300] for x in failure), sep="\n  ")
    print(f"{len(cases)} cases, {len(failures)} differences")
    sys.exit(bool(failures))


main()
