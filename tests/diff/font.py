"""Differential test of pdf_core::font against pdfminer.pdffont.

    .venv/Scripts/python.exe tests/diff/font.py [--exe PATH] [--ttf N] [--pdfs N] [--seed N]

Compares TrueType cmaps, every font object in the upstream PDFs, and generated font dictionaries:
name, flags, descent, decoding, and text, width and displacement per cid (floats by their bits).
"""

import argparse
import collections
import logging
import pathlib
import random
import struct
import subprocess
import sys
import tempfile
from io import BytesIO

from font_gen import FontGen
from font_ttf import random_font
from paths import UPSTREAM, example
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdffont import PDFUnicodeNotDefined, TrueTypeFont
from pdfminer.pdfinterp import PDFResourceManager
from pdfminer.pdfparser import PDFParser
from pdfminer.pdftypes import PDFObjRef, dict_value, int_value, resolve1, stream_value
from pdfminer.psparser import literal_name

SUBTYPES = {"Type0", "Type1", "MMType1", "TrueType", "Type3", "CIDFontType0", "CIDFontType2"}


class Rust:
    def __init__(self, exe):
        self.proc = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def ask(self, *fields):
        self.proc.stdin.write("\t".join(map(str, fields)).encode() + b"\n")
        self.proc.stdin.flush()
        answer = self.proc.stdout.readline().decode().rstrip("\n")
        if not answer:
            sys.exit(f"the Rust side died on {str(fields)[:300]}")
        return answer


class Report:
    def __init__(self):
        self.counts, self.unsupported, self.failures = collections.Counter(), collections.Counter(), []

    def compare(self, section, label, want, got):
        """An answer starting with "!" is an exception. "!U" is an allowed, counted, fallback."""
        self.counts[section] += 1
        want_parts, got_parts = want.split("|"), got.split("|")
        if got.startswith("!U"):
            outcome = "raises" if want.startswith("!") else "works"
            self.unsupported[f"{section}: {got[3:]} (original {outcome})"] += 1
            if section.startswith("real"):
                print(f"  {label}: {got}")
            return
        if len(want_parts) != len(got_parts):
            self.failures.append((section, label, want[:300], got[:300]))
            return
        self.counts[section + " glyphs"] += len(want_parts) - 1
        self.counts[section + " raising"] += want.startswith("!")
        for i, (w, g) in enumerate(zip(want_parts, got_parts)):
            if g.startswith("!U"):
                self.unsupported[f"{section} glyph: {g[3:]}"] += 1
            elif w != g and not (w.startswith("!") and g.startswith("!")):
                self.failures.append((section, f"{label} part {i}", w[:300], g[:300]))
                return


def num(x):
    if isinstance(x, int):
        return f"i{int(x)}"
    return "f" + struct.pack(">d", x).hex()


def failure(e):
    return f"!R {type(e).__name__}"


def glyph(font, cid):
    try:
        try:
            text = "t" + font.to_unichr(cid).encode("utf-8", "surrogatepass").hex()
        except PDFUnicodeNotDefined:
            text = "-"
        width, disp = num(font.char_width(cid)), "-"
        if font.is_vertical():
            vx, vy = font.char_disp(cid)
            # What LTChar computes, so that its TypeErrors count as this glyph's.
            _ = (vx is None or vx * 10 * 0.001, (1000 - vy) * 10 * 0.001)
            disp = f"{vx if vx is None else num(vx)},{num(vy)}"
        return f"{text} {width} {disp}"
    except Exception as e:
        return failure(e)


def interesting_cids(font, r):
    if not font.is_multibyte():
        return list(range(256))
    keys = {*font.widths, *font.disps, *getattr(font.unicode_map, "cid2unichr", ())}
    keys = sorted(int(k) for k in keys if 0 <= k <= 0xFFFF and k == int(k))
    keys = r.sample(keys, 400) if len(keys) > 400 else keys
    near = {k + 1 for k in keys if k < 0xFFFF}
    return sorted({*keys, *near, *range(0, 256, 3), *(r.randrange(65536) for _ in range(60))})


def original_font(doc, objid, r):
    """(answer, cids, string to decode)"""
    codes = bytes(r.choice([r.randrange(256), 0, 0x82]) for _ in range(r.randrange(24)))
    try:
        font = PDFResourceManager().get_font(None, dict_value(PDFObjRef(doc, objid)))
        cids = interesting_cids(font, r)
        name = font.fontname
        if isinstance(name, str):
            name = "s" + name.encode().hex()
        elif isinstance(name, bytes):
            name = "b" + name.hex()
        flags = f"{int(font.is_vertical())}{int(font.is_multibyte())}"
        head = f"{name} {flags} {num(font.get_descent())} {list(font.decode(codes))}"
    except Exception as e:
        return failure(e), [], codes
    return "|".join([head, *(glyph(font, cid) for cid in cids)]), cids, codes


def compare_fonts(rust, report, section, path, objids, r):
    doc = open_pdf(path)
    for objid in objids:
        # The original would fill all memory on these.
        if "oversized" in (got := rust.ask("F", path, objid, "", "")):
            report.compare(section, f"{path} object {objid}", "skipped", got)
            continue
        want, cids, codes = original_font(doc, objid, r)
        got = rust.ask("F", path, objid, ",".join(map(str, cids)), codes.hex())
        report.compare(section, f"{path} object {objid}", want, got)


def open_pdf(path):
    return PDFDocument(PDFParser(BytesIO(pathlib.Path(path).read_bytes())))


def font_objects(doc):
    for objid in sorted({i for xref in doc.xrefs for i in xref.get_objids()}):
        try:
            obj = doc.getobj(objid)
            if isinstance(obj, dict) and literal_name(resolve1(obj.get("Subtype"))) in SUBTYPES:
                yield objid, obj
        except Exception:
            continue


def font_file(spec, key):
    descriptor = dict_value(spec.get("FontDescriptor"))
    if key not in descriptor:
        return None
    try:
        strm = stream_value(descriptor[key])
        data = strm.get_data()
        return data[: int_value(strm.get("Length1", 0))] if key == "FontFile" else data
    except Exception:
        return None


def corpus():
    """[(path, objids)], TrueType files and Type 1 headers of the upstream PDFs."""
    found, ttf, type1 = [], {}, {}
    for path in sorted(UPSTREAM.rglob("*.pdf")):
        try:
            fonts = list(font_objects(open_pdf(path)))
        except Exception:
            continue
        found.append((path.as_posix(), [objid for objid, _ in fonts]))
        for _, spec in fonts:
            for key, files in [("FontFile2", ttf), ("FontFile", type1)]:
                if data := font_file(spec, key):
                    files[data] = None
    return found, list(ttf), list(type1)


def original_ttf(data):
    try:
        cmap = TrueTypeFont("x", BytesIO(data)).create_unicode_map().cid2unichr
        return "map " + ",".join(f"{g}:{ord(c)}" for g, c in sorted(cmap.items()) if 0 <= g <= 0xFFFF)
    except TrueTypeFont.CMapNotFound:
        return "none"
    except Exception as e:
        return failure(e)


def compare_ttf(rust, report, section, data):
    # Rust first: it refuses the tables on which the original would run for minutes.
    got = rust.ask("T", data.hex())
    want = "skipped" if got.startswith("!U") else original_ttf(data)
    report.compare(section, data.hex()[:200], want, got)


def cut_to_cmap(data):
    """Mutating a whole font mostly hits glyph outlines; keep the directory and the cmap."""
    font = TrueTypeFont("x", BytesIO(data))
    offset, length = font.tables.get(b"cmap", (0, 0))
    return data[: min(offset + length, 60000)] if offset < 60000 else b""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=example("font"))
    ap.add_argument("--ttf", type=int, default=6000)
    ap.add_argument("--pdfs", type=int, default=40)
    ap.add_argument("--fonts", type=int, default=150, help="fonts per generated PDF")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--only", choices=["ttf", "real", "generated"])
    args = ap.parse_args()
    logging.disable(logging.CRITICAL)
    rust, report, r = Rust(args.exe), Report(), random.Random(args.seed)
    found, ttf, type1 = corpus()
    print(f"corpus: {len(found)} PDFs, {sum(len(f) for _, f in found)} fonts, "
          f"{len(ttf)} TrueType files, {len(type1)} Type 1 headers")
    if args.only in (None, "ttf"):
        for data in ttf:
            compare_ttf(rust, report, "real TrueType", data)
        small = [cut for data in ttf if (cut := cut_to_cmap(data))]
        mutate = FontGen(args.seed, [], []).mutate
        for i in range(args.ttf):
            data = mutate(r.choice(small)) if small and i % 4 == 0 else random_font(r)
            compare_ttf(rust, report, "generated TrueType", data)
    if args.only in (None, "real"):
        for path, objids in found:
            compare_fonts(rust, report, "real fonts", path, objids, r)
    if args.only in (None, "generated"):
        files = [cut for data in ttf if (cut := cut_to_cmap(data))] + [random_font(r) for _ in range(50)]
        with tempfile.TemporaryDirectory() as tmp:
            for i in range(args.pdfs):
                gen = FontGen(args.seed * 1000 + i, files, type1)
                path = pathlib.Path(tmp) / f"fonts{i}.pdf"
                path.write_bytes(gen.build(args.fonts))
                compare_fonts(rust, report, "generated fonts", path.as_posix(), gen.fonts, r)
    for section, n in sorted(report.counts.items()):
        print(f"{section}: {n}")
    for why, n in report.unsupported.most_common():
        print(f"  unsupported {n}x {why}")
    print(f"differences: {len(report.failures)}")
    for failed in report.failures[:12]:
        print(*failed, sep="\n    ")
    sys.exit(bool(report.failures))


if __name__ == "__main__":
    main()
