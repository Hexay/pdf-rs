"""Differential test of pdf-layout's aggregator and text converter against pdfminer/pdfplumber.

Usage: aggregator.py EXE [--random N] [--pages N] [--jobs N] [--pdfs DIR]

Device calls are recorded as text lines while the original handles them; EXE (the diff_aggregator
example) replays them, and both sides dump the resulting page. Numbers are `i<int>` or
`f<ieee bits>`; strings are `x<utf-8 hex>`. Lines: `f` font, `P` page, `M` ctm, `G`/`g` figure,
`I` image, `p` path, `c` char, `T`/`t` tag, `E` dump, `X` run TextConverter on a tree.
"""

import argparse
import io
import logging
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from pdfminer.converter import PDFPageAggregator, TextConverter
from pdfminer.layout import LAParams
from pdfminer.pdffont import PDFUnicodeNotDefined
from pdfminer.pdfinterp import PDFPageInterpreter, PDFResourceManager
from pdfplumber.page import PDFPageAggregatorWithMarkedContent

sys.path.insert(0, str(Path(__file__).parent))
from aggregator_dump import dump, hexed, num, nums, tree  # noqa: E402
from paths import UPSTREAM  # noqa: E402

BEYOND = '! Unsupported("int beyond 2^53")'


class Recording:
    """Everything sent to the Rust side, with the expected answer of each block."""

    def __init__(self):
        self.lines, self.expected = [], []
        self.fonts, self.gstates, self.keep = {}, {}, []

    def font_id(self, font):
        if id(font) not in self.fonts:
            self.fonts[id(font)] = len(self.fonts)
            self.keep.append(font)
            self.lines.append(f"f {int(font.is_vertical())} {num(font.get_descent())}")
        return self.fonts[id(font)]

    def gstate_id(self, gs):
        key = (repr(gs.scolor), repr(gs.ncolor), repr(gs.dash))
        return self.gstates.setdefault(key, 2 * len(self.gstates) + (gs.dash is not None))


def recorder(base):
    class Recorder(base):
        def __init__(self, rec, pageno):
            super().__init__(PDFResourceManager(), pageno=pageno, laparams=None)
            self.rec, self.nested, self.big = rec, False, False

        def log(self, *parts):
            self.rec.lines.append(" ".join(map(str, parts)))

        def set_ctm(self, ctm):
            self.log("M", nums(ctm))
            super().set_ctm(ctm)

        def begin_page(self, page, ctm):
            marks = int(base is PDFPageAggregatorWithMarkedContent)
            self.log("P", self.pageno, marks, nums(page.mediabox), nums(ctm))
            super().begin_page(page, ctm)

        def begin_figure(self, name, bbox, matrix):
            self.log("G", hexed(name), nums(bbox), nums(matrix))
            super().begin_figure(name, bbox, matrix)

        def end_figure(self, name):
            self.log("g")
            super().end_figure(name)

        def render_image(self, name, stream):
            self.log("I", hexed(name))
            super().render_image(name, stream)

        def begin_tag(self, tag, props=None):
            if props is None:
                mcid = "-"
            elif not isinstance(props, dict):
                mcid = "L"
            elif "MCID" not in props:
                mcid = "0"
            else:
                mcid = f"{props['MCID']:+d}" if isinstance(props["MCID"], int) else "N"
            kind = "s" if isinstance(tag.name, str) else "b"
            self.log("T", kind, hexed(tag.name), mcid)
            super().begin_tag(tag, props)

        def end_tag(self):
            self.log("t")
            super().end_tag()

        def paint_path(self, gstate, stroke, fill, evenodd, path):
            if self.nested:
                return super().paint_path(gstate, stroke, fill, evenodd, path)
            flags = f"{stroke:d} {fill:d} {evenodd:d}"
            ops = " ".join(f"{op} {nums(args)}" for op, *args in path)
            self.log("p", self.rec.gstate_id(gstate), num(gstate.linewidth), flags, ops)
            self.nested = True
            super().paint_path(gstate, stroke, fill, evenodd, path)
            self.nested = False

        def render_char(self, matrix, font, fontsize, scaling, rise, cid, ncs, gs):
            try:
                text = hexed(font.to_unichr(cid))
            except PDFUnicodeNotDefined:
                text = "!"
            width, disp = font.char_width(cid), font.char_disp(cid)
            if not isinstance(disp, tuple):
                disp = "-"
            else:
                disp = f"N {num(disp[1])}" if disp[0] is None else f"V {nums(disp)}"
            ids = (self.rec.font_id(font), self.rec.gstate_id(gs))
            state = nums((*matrix, fontsize, scaling, rise))
            self.log("c", *ids, state, cid, num(width), disp, text)
            return super().render_char(matrix, font, fontsize, scaling, rise, cid, ncs, gs)

        def receive_layout(self, page):
            super().receive_layout(page)
            self.log("E")
            head = f"P {page.pageid} {nums(page.bbox)} {num(page.rotate)}"
            self.rec.expected.append(("page", "\n".join([head, *dump(self.rec, page)]), self.big))

    return Recorder


Marked = recorder(PDFPageAggregatorWithMarkedContent)
Plain = recorder(PDFPageAggregator)


def add_text(rec, page, show):
    out = io.StringIO()
    TextConverter(PDFResourceManager(), out, showpageno=show).receive_layout(page)
    rec.lines.append(f"X {page.pageid} {show:d} {' '.join(tree(page))}")
    rec.expected.append(("text", " " + hexed(out.getvalue()), False))


def normal(text):
    return "\n".join(" ".join(line.split()) for line in text.strip("\n").split("\n"))


def compare(exe, rec, label):
    """Returns ({kind: count}, [failure])."""
    if not rec.expected:
        return {}, []
    data = ("\n".join(rec.lines) + "\n").encode()
    run = subprocess.run([exe], input=data, capture_output=True)
    if run.returncode:
        return {}, [f"{label}: exit {run.returncode} {run.stderr[-500:]!r}"]
    got = run.stdout.decode().replace("\r", "").split("=\n")[:-1]
    counts, bad = {}, []
    if len(got) != len(rec.expected):
        bad.append(f"{label}: {len(got)} blocks, expected {len(rec.expected)}")
    for i, (g, (kind, want, big)) in enumerate(zip(got, rec.expected)):
        g, want = normal(g), normal(want)
        if big and g == BEYOND:
            kind = "refused big int"
        elif g != want:
            pairs = zip(g.split("\n"), want.split("\n"))
            diff = next((p for p in pairs if p[0] != p[1]), (len(g), len(want)))
            bad.append(f"{label} block {i} ({kind}):\n  got  {diff[0]}\n  want {diff[1]}")
        counts[kind] = counts.get(kind, 0) + 1
        for line in want.split("\n") if kind == "page" else ():
            name = line.split(" ")[0]
            if name not in "Pf":
                counts[name] = counts.get(name, 0) + 1
    return counts, bad


def run_pdf(args):
    from pdfminer.pdfdocument import PDFDocument
    from pdfminer.pdfpage import PDFPage
    from pdfminer.pdfparser import PDFParser

    exe, path, max_pages = args
    logging.disable(logging.CRITICAL)
    rec, raised = Recording(), []
    try:
        with open(path, "rb") as fp:
            for i, page in enumerate(PDFPage.create_pages(PDFDocument(PDFParser(fp)))):
                if i >= max_pages:
                    break
                device = (Plain if i % 4 == 3 else Marked)(rec, i + 1)
                start = len(rec.lines)
                try:
                    PDFPageInterpreter(PDFResourceManager(), device).process_page(page)
                    result = device.get_result()
                    add_text(rec, result, False)
                    result.analyze(LAParams(all_texts=i % 2 == 0, detect_vertical=i % 3 == 0))
                    add_text(rec, result, True)
                except Exception as e:
                    # Raises before the dump: keep the fonts, drop the page's events.
                    if "E" not in rec.lines[start:]:
                        rec.lines[start:] = [s for s in rec.lines[start:] if s[0] == "f"]
                    raised.append(type(e).__name__)
    except Exception as e:
        raised.append(type(e).__name__)
    counts, bad = compare(exe, rec, Path(path).name)
    for name in raised:
        counts[f"skipped: {name}"] = counts.get(f"skipped: {name}", 0) + 1
    return counts, bad


def run_random(args):
    from aggregator_random import generate

    exe, seed, pages = args
    logging.disable(logging.CRITICAL)
    rec = Recording()
    generate(seed, pages, rec, Marked, Plain, add_text)
    return compare(exe, rec, f"random seed {seed}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("exe")
    ap.add_argument("--random", type=int, default=20000, help="random pages")
    ap.add_argument("--pages", type=int, default=10, help="pages per PDF")
    ap.add_argument("--jobs", type=int, default=6)
    ap.add_argument("--pdfs", default=UPSTREAM)
    opts = ap.parse_args()
    pdfs = sorted(str(p) for p in Path(opts.pdfs).rglob("*.pdf"))
    ok = True
    with ProcessPoolExecutor(opts.jobs) as pool:
        for title, results in (
            ("random", pool.map(run_random, [(opts.exe, s, 200) for s in range(opts.random // 200)])),
            (f"{len(pdfs)} PDFs", pool.map(run_pdf, [(opts.exe, p, opts.pages) for p in pdfs])),
        ):
            total, bad = {}, []
            for counts, failures in results:
                bad += failures
                for k, v in counts.items():
                    total[k] = total.get(k, 0) + v
            print(f"{title}: {len(bad)} differences; compared {total}")
            print("\n".join(b[:3000] for b in bad[:5]))
            ok &= not bad
    sys.exit(not ok)


if __name__ == "__main__":
    main()
