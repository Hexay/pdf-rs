"""Seeded random LTPage trees built from pdfminer's own classes."""

import random
import struct

from pdfminer.layout import (
    LTAnno,
    LTChar,
    LTComponent,
    LTContainer,
    LTCurve,
    LTFigure,
    LTImage,
    LTLine,
    LTPage,
    LTRect,
    LTTextBoxHorizontal,
    LTTextBoxVertical,
    LTTextGroupLRTB,
    LTTextGroupTBRL,
    LTTextLineHorizontal,
    LTTextLineVertical,
)
from pdfminer.pdfcolor import PDFColorSpace
from pdfminer.pdfinterp import PDFGraphicState
from pdfminer.pdftypes import PDFStream

TEXTS = [
    "a", "B", "fi", "", " ", "\t", "\n", "\x0b", "\x0c", "\r", "\x00", "\x1c", "\x1f", "\x85",
    "\xa0", "\u2003", "\u3000", "\u200b", "&", "<", ">", '"', "'", "a<&>\x01\"'\x08b", "(cid:12)",
    "\u00e9", "\u4e2d", "\U0001f600", " x ", "\x7f", "\u2028", "\ufeff", "\x0e\x0fz",
]
FONTS = [
    "Arial", "ABCDEF+Arial-BoldItalic", "A+B+Times<&>'\"", "", "+", "Bold", "Italic", "\u5b8b\u4f53",
    "unknown", "Helvetica-Oblique", "x\x01\ny",
]
BYTES_FONTS = [b"Arial", b"\xcb\xce\xcc\xe5", b"", b"Bold&Italic"]
NAMES = ["P1", "", "it's", '"q"', "'\"", "a\\b", "\n\t\r", "\x00\x7f", "b'\\xff'", "/x&<"]
SPACES = ["DeviceGray", "DeviceRGB", "ICCBased", "Pattern", "Separation", "<&>"]


class Random:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.wild = seed % 4 == 0
        self.bytes_fonts = seed % 7 == 0
        self.fonts = self.r.sample(FONTS, 3) + (
            self.r.sample(BYTES_FONTS, 1) if self.bytes_fonts else []
        )
        self.gstates = [self.gstate() for _ in range(4)]

    def num(self):
        r = self.r
        kind = r.randrange(14)
        if self.wild and r.random() < 0.02:
            return r.choice([
                float("inf"), float("-inf"), float("nan"), 1e308, -1e308, 5e-324, 1e22, 1e16,
                9999999999999998.0, 2**52, -(2**52) - 1, 2**53 - 1, 1e19, 123456789012345680.0,
                struct.unpack("<d", r.randbytes(8))[0],
            ])
        if kind < 3:
            return r.randint(-50, 900)
        if kind < 5:
            return r.randint(-8000, 80000) / 16  # exact ties at three decimals
        if kind == 5:
            return r.choice([0, 0.0, -0.0, 1.0, -0.0004, 0.0005, 1e-5, -1e-7, 0.1 + 0.2, 1.0005])
        if kind < 8:
            return round(r.uniform(-10, 800), r.randint(0, 6))
        return r.uniform(-10, 800)

    def nums(self, n):
        return tuple(self.num() for _ in range(n))

    def gstate(self):
        g = PDFGraphicState()
        base = self.r.choice([self.num(), self.nums(3), self.nums(4)])
        name = self.r.choice(NAMES)
        g.ncolor = self.r.choice([base, base, base, name, (base, name)])
        g.ncs = PDFColorSpace(self.r.choice(SPACES), 1)
        return g

    def char(self, near=None):
        ch = LTChar.__new__(LTChar)
        same = near is not None and self.r.random() < 0.8
        bbox = self.nums(4)
        if same:
            bbox = (bbox[0], near.bbox[1], bbox[2], near.bbox[3])
        LTComponent.__init__(ch, bbox)
        ch._text = self.r.choice(TEXTS) if self.r.random() < 0.4 else self.r.choice("abcXYZ ")
        ch.fontname = near.fontname if same else self.r.choice(self.fonts)
        ch.graphicstate = near.graphicstate if same else self.r.choice(self.gstates)
        ch.ncs = ch.graphicstate.ncs
        # * 1: real sizes are distinct objects, and `!=` on tuples sees NaN identity
        ch.size = near.size * 1.0 if same else self.r.choice([self.num(), ch.width, ch.height])
        return ch

    def chars(self, n):
        out = []
        for _ in range(n):
            out.append(self.char(out[-1] if out else None))
        return out

    def line(self):
        ln = self.r.choice([LTTextLineHorizontal, LTTextLineVertical])(0.1)
        for ch in self.chars(self.r.randint(0, 9)):
            LTContainer.add(ln, ch)
            if self.r.random() < 0.15:
                LTContainer.add(ln, LTAnno(" "))
        if self.r.random() < 0.9:
            LTContainer.add(ln, LTAnno("\n"))
        ln.set_bbox(self.nums(4))
        return ln

    def boxes(self, n, indexed):
        out = []
        for i in range(n):
            box = self.r.choice([LTTextBoxHorizontal, LTTextBoxVertical])()
            for _ in range(self.r.randint(0, 3)):
                LTContainer.add(box, self.line())
            box.set_bbox(self.nums(4))
            box.index = i if indexed else -1
            out.append(box)
        return out

    def groups(self, boxes):
        nodes = list(boxes)
        while len(nodes) > self.r.choice([1, 1, 2]):
            a = nodes.pop(self.r.randrange(len(nodes)))
            b = nodes.pop(self.r.randrange(len(nodes)))
            g = self.r.choice([LTTextGroupLRTB, LTTextGroupTBRL])([])
            LTContainer.add(g, a)
            LTContainer.add(g, b)
            g.set_bbox(self.nums(4))
            nodes.append(g)
        return nodes

    def graphic(self):
        lw, k = self.num(), self.r.randrange(4)
        if k == 0:
            return LTLine(lw, self.nums(2), self.nums(2))
        if k == 1:
            return LTRect(lw, self.nums(4))
        if k == 2:
            return LTCurve(lw, [self.nums(2) for _ in range(self.r.randint(0, 6))])
        return LTImage("Im<0>", PDFStream({}, b""), self.nums(4))

    def fill(self, c, depth):
        r = self.r
        if r.random() < 0.7:
            indexed = r.random() < 0.8
            boxes = self.boxes(r.randint(0, 6), indexed)
            c.extend(boxes)
            if indexed and boxes:
                c.groups = self.groups(boxes)
        for _ in range(r.randint(0, 5)):
            k = r.randrange(5)
            if k == 0 and depth < 4:
                fig = LTFigure(r.choice(["Fm1", "a<&>'\"", "", "1234567"]), self.nums(4), (1, 0, 0, 1, 0, 0))
                fig.set_bbox(self.nums(4))
                self.fill(fig, depth + 1)
                c.add(fig)
            elif k == 1:
                c.extend(self.chars(r.randint(1, 8)))
            elif k == 2:
                c.add(self.line())
            else:
                c.add(self.graphic())

    def pages(self):
        out = []
        for i in range(self.r.randint(0, 3)):
            rotate = 0 if self.r.random() < 0.8 else self.num()
            page = LTPage(i + 1, (0, 0, *self.nums(2)), rotate)
            self.fill(page, 0)
            out.append(page)
        return out

    def jobs(self):
        r = self.r
        codec = r.choice([None, "", "utf-8", "utf8", "latin-1", "ascii", "cp1252"])
        scale = r.choice([1, 1.0, 2, 0.5, 1.5, 0, -1, 0.1, self.num()])
        html = dict(
            scale=scale,
            fontscale=r.choice([1.0, 1, 0.75, self.num()]),
            pagemargin=r.choice([50, 0, -7, 1234]),
        )
        flag = r.random() < 0.5
        return [
            *(("html", codec, flag, {**html, "layoutmode": m}) for m in ("normal", "exact", "loose", "Odd")),
            ("xml", codec, flag, {}),
            ("hocr", codec, flag, {}),
        ]
