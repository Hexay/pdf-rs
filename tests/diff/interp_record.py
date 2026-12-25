"""Runs the original interpreter while recording what it read and what it sent to the device.

A case is one line of tokens:
    ("page" rotate mediabox*4 | "ctm" num*6) caching resources contents
    n (objid obj)*              objects that were resolved
    n (streamids script)*       parsed content per tuple of stream ids; P-1 marks an exception
    n (flags n (Sbytes n cid*)*)*   fonts: multibyte, vertical, int advance; decoded strings
Font dicts carry an extra /__font key with the font's index (-1: loading raised).
"""

import struct

from pdfminer import pdfinterp
from pdfminer.layout import LTFigure
from pdfminer.pdfdevice import PDFTextDevice
from pdfminer.pdftypes import PDFObjRef, PDFStream
from pdfminer.psparser import PSKeyword, PSLiteral
from pdfminer.utils import mult_matrix

ORIGINAL_RESOLVE = PDFObjRef.resolve
ORIGINAL_PARSER = pdfinterp.PDFContentParser


class NotEncodable(Exception):
    pass


def enc(o, fonts=None):
    if o is None:
        return "N"
    if isinstance(o, bool):
        return "T" if o else "F"
    if isinstance(o, int):
        if not -(2**63) <= o < 2**63:
            raise NotEncodable("int beyond i64")
        return f"I{o}"
    if isinstance(o, float):
        return "Rnan" if o != o else "R" + struct.pack(">d", o).hex()
    if isinstance(o, bytes):
        return "S" + o.hex()
    if isinstance(o, PSLiteral):
        return "n" + o.name.encode().hex() if isinstance(o.name, str) else "b" + o.name.hex()
    if isinstance(o, PSKeyword):
        return "K" + o.name.hex()
    if isinstance(o, PDFObjRef):
        return f"P{o.objid}"
    if isinstance(o, (list, tuple)):
        return " ".join([f"A{len(o)}", *(enc(x, fonts) for x in o)])
    if isinstance(o, dict):
        index = fonts.get(id(o)) if fonts else None
        extra = [] if index is None else ["k" + b"__font".hex(), f"I{index}"]
        return " ".join([f"D{len(o) + bool(extra)}", *entries(o, fonts), *extra])
    if isinstance(o, PDFStream):
        objid = "-" if o.objid is None else o.objid
        return " ".join([f"O{objid} {len(o.attrs)}", *entries(o.attrs, fonts)])
    raise NotEncodable(type(o).__name__)


def entries(d, fonts):
    for k, v in d.items():
        yield "k" + k.encode().hex()
        yield enc(v, fonts)


def nums(values):
    return "".join(" " + enc(v) for v in values)


def color(c):
    if isinstance(c, str):
        return f" '{c}'"
    if isinstance(c, tuple):
        if len(c) == 2:
            return f"{color(c[0])}+'{c[1]}'"
        return " (" + nums(c)
    return nums([c])


class Recorder(PDFTextDevice):
    def __init__(self, rsrcmgr):
        super().__init__(rsrcmgr)
        self.events = []
        self.last = None

    def event(self, text):
        self.events.append(text)

    def gstate(self, g):
        s = "G" + nums([g.linewidth, g.linecap, g.linejoin, g.miterlimit, g.intent, g.flatness])
        if g.dash is not None:
            s += " dash" + nums(g.dash)
        for c, space in ((g.scolor, g.scs), (g.ncolor, g.ncs)):
            s += f"{color(c)} {space.name}:{space.ncomponents}"
        if s != self.last:
            self.event(s)
            self.last = s

    def set_ctm(self, ctm):
        super().set_ctm(ctm)
        self.event("ctm" + nums(ctm))

    def begin_figure(self, name, bbox, matrix):
        # What PDFLayoutAnalyzer does, for its exceptions.
        LTFigure(name, bbox, mult_matrix(matrix, self.ctm))
        name = "#" if len(name) > 8 and name.isascii() and name.isdigit() else name
        # Num has no bools; only arithmetic is done on these.
        values = [int(v) if isinstance(v, bool) else v for v in (*bbox, *matrix)]
        self.event(f"fig {name}" + nums(values))

    def end_figure(self, name):
        self.event("endfig")

    def paint_path(self, graphicstate, stroke, fill, evenodd, path):
        self.gstate(graphicstate)
        ops = "".join(f" {op[0]}" + nums(op[1:]) for op in path)
        self.event(f"path {stroke:d}{fill:d}{evenodd:d}" + ops)

    def render_image(self, name, stream):
        self.event("image " + enc(stream))

    def render_char(self, matrix, font, fontsize, scaling, rise, cid, ncs, graphicstate):
        assert ncs is graphicstate.ncs
        self.gstate(graphicstate)
        self.event(f"char {font.index} {cid}" + nums([*matrix, fontsize, scaling, rise]))
        if getattr(font, "int_advance", False):
            return cid % 7
        return (cid * 37 % 1000) * 0.001 * fontsize * scaling

    def begin_tag(self, tag, props=None):
        self.event(f"tag {enc(tag)} {'-' if props is None else enc(props)}")

    def end_tag(self):
        self.event("endtag")


class Session:
    """Records one run; `parser` builds the content parser for a list of streams."""

    def __init__(self, parser, caching=True):
        self.objects, self.scripts, self.font_ids = {}, {}, {}
        self.fonts = [["000", {}]]
        self.keep = []
        self.paused = False
        self.caching = caching
        self.parser = parser
        self.rsrcmgr = pdfinterp.PDFResourceManager(caching=caching)
        self.original_get_font = self.rsrcmgr.get_font
        self.rsrcmgr.get_font = self.get_font

    def resolve(self, ref, default=None):
        value = ORIGINAL_RESOLVE(ref, default)
        if not self.paused:
            self.objects.setdefault(ref.objid, value)
        return value

    def get_font(self, objid, spec):
        if self.paused:
            return self.original_get_font(objid, spec)
        self.keep.append(spec)
        self.paused = True
        try:
            font = self.original_get_font(objid, spec)
        except Exception:
            self.font_ids[id(spec)] = -1
            raise
        finally:
            self.paused = False
        if "decode" in vars(font):
            return font
        if spec:
            index = self.font_ids.setdefault(id(spec), len(self.fonts))
            if index == len(self.fonts):
                self.fonts.append(None)
        else:
            index = 0
        flags = f"{font.is_multibyte():d}{font.is_vertical():d}"
        flags += f"{getattr(font, 'int_advance', False):d}"
        if self.fonts[index] is None or index == 0:
            self.fonts[index] = [flags, self.fonts[0][1] if index == 0 else {}]
        table, decode = self.fonts[index][1], type(font).decode

        def recording_decode(data):
            cids = table[data] = list(decode(font, data))
            return cids

        font.index, font.decode = index, recording_decode
        return font

    def make_parser(self, streams):
        parser = self.parser(streams)
        script = self.scripts[",".join(str(s.objid) for s in streams)] = []
        original = parser.nextobject

        def nextobject():
            try:
                item = original()
            except pdfinterp.PSEOF:
                raise
            except Exception:
                script.append(PDFObjRef(None, -1))
                raise
            script.append(item[1])
            return item

        parser.nextobject = nextobject
        return parser

    def run(self, resources, contents, page=None, ctm=None):
        """Returns (case line, expected output)."""
        device = Recorder(self.rsrcmgr)
        interp = pdfinterp.PDFPageInterpreter(self.rsrcmgr, device)
        PDFObjRef.resolve = lambda ref, default=None: self.resolve(ref, default)
        pdfinterp.PDFContentParser = self.make_parser
        try:
            if page is not None:
                interp.process_page(page)
            else:
                interp.render_contents(resources, contents, ctm=ctm)
            result = "|" + "|".join([*device.events, "=ok"])
        except NotEncodable:
            raise
        except Exception as e:
            result = f"=raises {type(e).__name__}"
        finally:
            PDFObjRef.resolve = ORIGINAL_RESOLVE
            pdfinterp.PDFContentParser = ORIGINAL_PARSER
        if page is not None:
            head = f"page {page.rotate}" + nums(page.mediabox)
        else:
            head = "ctm" + nums(ctm)
        ids = self.font_ids
        parts = [head, str(int(self.caching)), enc(resources, ids), enc(contents, ids)]
        parts.append(str(len(self.objects)))
        parts += [f"{k} {enc(v, ids)}" for k, v in self.objects.items()]
        parts.append(str(len(self.scripts)))
        parts += [f"{k} {enc(v, ids)}" for k, v in self.scripts.items()]
        parts.append(str(len(self.fonts)))
        for flags, table in self.fonts:
            parts.append(f"{flags} {len(table)}")
            parts += [f"S{k.hex()} {len(v)} " + " ".join(map(str, v)) for k, v in table.items()]
        return " ".join(parts), result
