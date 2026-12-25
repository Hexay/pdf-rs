"""Seeded random device calls for aggregator.py."""

import random
from types import SimpleNamespace

from pdfminer.layout import LAParams
from pdfminer.pdffont import PDFUnicodeNotDefined
from pdfminer.pdfinterp import PDFGraphicState
from pdfminer.pdftypes import PDFStream
from pdfminer.psparser import LIT

SPECIAL = [0, 0.0, -0.0, 1, -1, 1.0, -1.0, 5e-324, 1e-300, 1e300, -1e300, 2**31 - 1, 2.0**31]
BROKEN = [float("nan"), float("inf"), float("-inf")]
ROTATIONS = [(1, 0, 0, 1), (0, -1, 1, 0), (-1, 0, 0, -1), (0, 1, -1, 0), (1, 0, 0, -1), (0, 0, 0, 0)]
SHAPES = ["mlllh", "mllll", "mllllh", "mlh", "ml", "mllh", "m", "mh", "", "lll", "mm", "mlm", "h"]
TAGS = ["P", "Span", "H1", "", "é\x16\x18\x7f\x80\xa0\xad\xff", "Ā", "日本", "\x00\x1f~"]
RAW_TAGS = [
    b"\xfe\xff\x00A\xd8\x00\x00B\xdc\x00\xd8\x3d\xde\x00\x00", b"\xfe\xff\xd8\x00", b"\xfe\xff",
    bytes(range(128, 256)), b"\xff\xfeA", b"\xfe\xff\xd8\x00\xd8\x00\xdc\x00\xd8",
]  # fmt: skip


class Font:
    def __init__(self, r, value):
        self.fontname, self.vertical = "Font", r.random() < 0.3
        self.descent = r.choice([value(), -0.2, 0, r.uniform(-1, 0)])
        self.default = value()
        self.widths = [r.choice([value(), r.randint(0, 1000) * 0.001]) for _ in range(20)]
        self.disps = [
            (r.choice([None, value(), r.randint(0, 1000)]), r.choice([880, value()]))
            for _ in range(20)
        ]

    def is_vertical(self):
        return self.vertical

    def get_descent(self):
        return self.descent

    def char_width(self, cid):
        return self.widths[cid % 20]

    def char_disp(self, cid):
        return self.disps[cid % 20] if self.vertical else 0

    def to_unichr(self, cid):
        if cid % 7 == 0:
            raise PDFUnicodeNotDefined(None, cid)
        return ["a", " ", "", "ffi", "é", "\U0001f600", "\n"][cid % 5 + cid % 3]


class Generator:
    def __init__(self, seed, rec):
        self.r, self.rec, self.mode = random.Random(seed), rec, "sane"
        self.stream = PDFStream({}, b"")

    def value(self):
        r, roll = self.r, self.r.random()
        if self.mode == "big" and roll < 0.2:
            return r.choice([-1, 1]) * r.randrange(1 << r.randint(20, 52), 1 << 53)
        if self.mode == "wild" and roll < 0.1:
            return r.choice(SPECIAL + BROKEN)
        if roll < 0.35:
            return r.randint(-20, 800)
        if roll < 0.5:
            return r.choice([0, 0.0, 1, 1.0, 0.5, -0.5, 72, 72.0])
        return r.choice([r.uniform(-50, 800), round(r.uniform(-50, 800), 2), r.gauss(0, 1)])

    def matrix(self):
        r = self.r
        if r.random() < 0.6:
            linear = r.choice(ROTATIONS)
            if r.random() < 0.5:
                linear = tuple(v * r.choice([1.0, 0.24, 12]) for v in linear)
        else:
            linear = tuple(self.value() for _ in range(4))
        return (*linear, self.value(), self.value())

    def path(self):
        r = self.r
        if r.random() < 0.7:
            shape = "".join(r.choice(SHAPES) for _ in range(r.choice([1, 1, 1, 2, 3])))
        else:
            shape = "".join(r.choice("mllchvy") for _ in range(r.randint(0, 9)))
        # Few distinct coordinates, so closed loops and axis-aligned boxes are common.
        cast = float if r.random() < 0.8 else lambda v: v
        xs, ys = ([cast(self.value()) for _ in range(2)] for _ in range(2))
        corners = [(0, 0), (1, 0), (1, 1), (0, 1)]
        if r.random() < 0.5:
            corners = [(0, 0), (0, 1), (1, 1), (1, 0)]
        path, i = [], 0
        for op in shape:
            i = 0 if op == "m" else i + 1
            args = []
            for _ in range({"h": 0, "c": 3, "v": 2, "y": 2}.get(op, 1)):
                a, b = corners[i % 4] if r.random() < 0.93 else r.choice(corners)
                args += [xs[a], ys[b]]
            path.append((op, *args))
        return path

    def gstate(self):
        gs = PDFGraphicState()
        gs.linewidth = self.value()
        gs.scolor = self.r.choice([0, 0.5, (0.1, 0.2, 0.3)])
        gs.ncolor = self.r.choice([1, "P1", (0.1, 0.2, 0.3, 1)])
        gs.dash = self.r.choice([None, ([], 0), ([3, 2], 1)])
        return gs

    def event(self, dev, fonts, depth):
        r = self.r
        kind = r.choices("cpMTtGI", [40, 30, 6, 6, 4, 6, 4])[0]
        if kind == "c":
            font, gs = r.choice(fonts), self.gstate()
            rise = r.choice([0, 0, self.value()])
            scaling = r.choice([1.0, 1.0, 0.8, -1.0, 1, self.value()])
            matrix = self.matrix()
            for _ in range(r.randint(1, 6)):
                adv = dev.render_char(
                    matrix, font, self.value(), scaling, rise, r.randint(0, 70000), gs.ncs, gs
                )
                matrix = (*matrix[:4], matrix[4] + adv, matrix[5])
        elif kind == "p":
            flags = [r.random() < 0.5 for _ in range(3)]
            dev.paint_path(self.gstate(), *flags, self.path())
        elif kind == "M":
            dev.set_ctm(self.matrix())
        elif kind == "T":
            props = r.choice([None, {}, {"MCID": r.randint(-1, 99)}, {"MCID": None}, LIT("Pr")])
            dev.begin_tag(LIT(r.choice(TAGS + RAW_TAGS)), props)
        elif kind == "t":
            dev.end_tag()
        elif kind == "G" and depth < 4:
            dev.begin_figure(f"Fm{r.randint(0, 9)}", self.matrix()[2:], self.matrix())
            for _ in range(r.randint(0, 6)):
                self.event(dev, fonts, depth + 1)
            dev.end_figure("")
        elif kind == "I" and depth:
            dev.render_image("Im", self.stream)

    def page(self, pageno, classes):
        r = self.r
        self.mode = r.choices(["sane", "wild", "big"], [6, 3, 2])[0]
        dev = r.choice(classes)(self.rec, pageno)
        dev.big = self.mode != "sane"
        fonts = [Font(r, self.value) for _ in range(3)]
        box = [self.value() for _ in range(4)]
        ctm = self.matrix()
        dev.begin_page(SimpleNamespace(mediabox=box), ctm)
        dev.set_ctm(ctm)
        for _ in range(r.randint(0, 5 if self.mode == "big" else 25)):
            self.event(dev, fonts, 0)
        dev.end_page(None)
        return dev


def generate(seed, pages, rec, marked, plain, add_text):
    gen = Generator(seed, rec)
    for pageno in range(pages):
        dev = gen.page(pageno, [marked, marked, plain])
        page = dev.get_result()
        add_text(rec, page, pageno % 2 == 0)
        if gen.mode == "sane" and pageno % 3 == 0 and max(map(abs, page.bbox)) < 1e4:
            for obj in page:
                if max(map(abs, obj.bbox)) > 1e5:
                    break
            else:
                page.analyze(LAParams(all_texts=True))
                add_text(rec, page, True)
