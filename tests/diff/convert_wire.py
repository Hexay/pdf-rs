"""Serialises pdfminer LTPage trees for crates/pdf-layout/examples/diff_convert.rs."""

import struct
import subprocess

from pdfminer.layout import (
    LTAnno,
    LTChar,
    LTCurve,
    LTFigure,
    LTImage,
    LTLine,
    LTRect,
    LTTextBox,
    LTTextBoxVertical,
    LTTextGroup,
    LTTextGroupTBRL,
    LTTextLine,
    LTTextLineVertical,
)

ANNO = {" ": 0xFFFFFFFF, "\n": 0xFFFFFFFE}


class NotRepresentable(Exception):
    """A value the Rust types cannot hold; the aggregator has to refuse such pages."""


def u32(n):
    return struct.pack("<I", n)


def num(x):
    if type(x) is int:
        if abs(x) >= 2**53:
            raise NotRepresentable("int beyond 2^53")
        return struct.pack("<Bd", 1, x)
    if type(x) is not float:
        raise NotRepresentable(f"number of type {type(x).__name__}")
    return struct.pack("<Bd", 0, x)


def nums(xs):
    return b"".join(map(num, xs))


def text(s):
    if type(s) is not str:
        raise NotRepresentable(f"text of type {type(s).__name__}")
    try:
        b = s.encode("utf-8")
    except UnicodeEncodeError:
        raise NotRepresentable("lone surrogate") from None
    return u32(len(b)) + b


def seq(xs, f):
    xs = list(xs)
    return u32(len(xs)) + b"".join(map(f, xs))


def color(c):
    if isinstance(c, str):
        return b"\x03" + text(c)
    if not isinstance(c, tuple):
        return b"\x00" + num(c)
    if len(c) == 2:
        return b"\x04" + color(c[0]) + text(c[1])
    return {3: b"\x01", 4: b"\x02"}[len(c)] + nums(c)


class Table:
    def __init__(self):
        self.ids, self.rows = {}, []

    def index(self, key, encode):
        if key not in self.ids:
            self.ids[key] = len(self.rows)
            self.rows.append(encode())
        return u32(self.ids[key])

    def dump(self):
        return u32(len(self.rows)) + b"".join(self.rows)


class Tree:
    def __init__(self, pages):
        self.fonts, self.gstates = Table(), Table()
        body = seq(pages, self.page)
        self.data = b"\x00" + self.fonts.dump() + self.gstates.dump() + body

    @staticmethod
    def font(name):
        if isinstance(name, bytes):
            return b"\x01" + u32(len(name)) + name
        return b"\x00" + text(name)

    def page(self, p):
        return (
            struct.pack("<q", p.pageid) + nums(p.bbox) + num(p.rotate) + self.container(p)
        )

    def container(self, c):
        chars = []

        def char(ch):
            g = ch.graphicstate
            chars.append(
                nums(ch.bbox)
                + num(ch.size)
                + text(ch.get_text())
                + self.fonts.index(
                    (type(ch.fontname), ch.fontname), lambda: self.font(ch.fontname)
                )
                + self.gstates.index(
                    (id(g), ch.ncs.name), lambda: text(ch.ncs.name) + color(g.ncolor)
                )
            )
            return u32(len(chars) - 1)

        def line(ln):
            return (
                bytes([isinstance(ln, LTTextLineVertical)])
                + nums(ln.bbox)
                + seq(ln, lambda o: u32(ANNO[o.get_text()]) if isinstance(o, LTAnno) else char(o))
            )

        def item(o):
            if isinstance(o, LTChar):
                return b"\x00" + char(o)
            if isinstance(o, LTCurve):
                kind = 1 if isinstance(o, LTLine) else 2 if isinstance(o, LTRect) else 3
                return bytes([kind]) + nums(o.bbox) + num(o.linewidth) + seq(o.pts, nums)
            if isinstance(o, LTImage):
                return b"\x04" + nums(o.bbox)
            if isinstance(o, LTFigure):
                return b"\x05" + text(o.name) + nums(o.bbox) + self.container(o)
            if isinstance(o, LTTextBox):
                return (
                    bytes([6, isinstance(o, LTTextBoxVertical)])
                    + nums(o.bbox)
                    + struct.pack("<q", o.index)
                    + seq(o, line)
                )
            assert isinstance(o, LTTextLine), o
            return b"\x07" + line(o)

        def group(g):
            if isinstance(g, LTTextBox):
                return b"\x00" + struct.pack("<q", g.index)
            assert isinstance(g, LTTextGroup), g
            return b"\x01" + nums(g.bbox) + seq(g, group)

        items = seq(c, item)
        groups = b"\x00" if c.groups is None else b"\x01" + seq(c.groups, group)
        return u32(len(chars)) + b"".join(chars) + items + groups


KINDS = {"html": 0, "xml": 1, "hocr": 2}


def job(kind, codec, flag, scale=1, fontscale=1.0, layoutmode="normal", pagemargin=50):
    out = bytes([KINDS[kind]])
    out += b"\x00" if codec is None else b"\x01" + text(codec)
    out += bytes([flag])
    if kind == "html":
        out += num(scale) + num(fontscale) + text(layoutmode) + struct.pack("<q", pagemargin)
    return out


class Peer:
    def __init__(self, exe):
        self.proc = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def send(self, frame, replies):
        self.proc.stdin.write(u32(len(frame)) + frame)
        self.proc.stdin.flush()
        out = []
        for _ in range(replies):
            head = self.proc.stdout.read(13)
            assert len(head) == 13, f"peer died: {self.proc.poll()}"
            status, nanos, size = struct.unpack("<BQI", head)
            out.append((status, self.proc.stdout.read(size).decode("utf-8"), nanos))
        return out

    def convert(self, tree, jobs):
        return self.send(tree.data + seq(jobs, bytes), len(jobs))

    def format_numbers(self, matrices):
        return self.send(b"\x01" + seq(matrices, nums), 1)[0][1]
