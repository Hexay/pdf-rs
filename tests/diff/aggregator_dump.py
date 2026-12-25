"""Text form of layout objects, mirrored by the diff_aggregator example's dump.rs."""

import struct

from pdfminer.layout import (
    LTAnno,
    LTChar,
    LTContainer,
    LTCurve,
    LTFigure,
    LTImage,
    LTTextBox,
    LTTextLine,
)


def patch_ltchar():
    """Remember which font made a char; LTChar itself only keeps the name."""
    original = LTChar.__init__

    def init(self, matrix, font, *args):
        original(self, matrix, font, *args)
        self.font = font

    LTChar.__init__ = init


patch_ltchar()


def num(v):
    if isinstance(v, int):
        return f"i{int(v)}"
    assert isinstance(v, float), type(v)
    return "fnan" if v != v else "f" + struct.pack(">d", v).hex()


def nums(vs):
    return " ".join(map(num, vs))


def hexed(s):
    return "x" + (s if isinstance(s, bytes) else s.encode()).hex()


def mark(obj):
    if not hasattr(obj, "mcid"):
        return "-"
    mcid = str(obj.mcid) if isinstance(obj.mcid, int) else "N"
    return f"{mcid} {'N' if obj.tag is None else hexed(obj.tag)}"


def dump(rec, container):
    for o in container:
        if isinstance(o, LTChar):
            assert o.bbox == (o.x0, o.y0, o.x1, o.y1) or any(v != v for v in o.bbox)
            yield (
                f"C F{rec.fonts[id(o.font)]} {rec.gstate_id(o.graphicstate)} {o.upright:d} {nums(o.bbox)} "
                f"{nums((o.width, o.height, o.size, o.adv))} {nums(o.matrix)} "
                f"{hexed(o.get_text())} {mark(o)}"
            )
        elif isinstance(o, LTCurve):
            gid = rec.gstates[
                repr(o.stroking_color), repr(o.non_stroking_color), repr(o.dashing_style)
            ]
            dash = gid if gid % 2 else -1
            path = "".join(
                f" {op}" + "".join(" " + nums(p) for p in pts) for op, *pts in o.original_path
            )
            yield (
                f"{type(o).__name__[2:]} {gid} {gid + 1} {dash} "
                f"[{o.stroke:d}, {o.fill:d}, {o.evenodd:d}] {nums(o.bbox)} {num(o.linewidth)} "
                f"{' '.join(map(nums, o.pts))}{path} {mark(o)}"
            )
        elif isinstance(o, LTImage):
            yield f"I {hexed(o.name)} {nums(o.bbox)} {mark(o)}"
        else:
            assert isinstance(o, LTFigure)
            yield f"F {hexed(o.name)} {nums(o.bbox)} {nums(o.matrix)} {mark(o)}"
            yield from dump(rec, o)
            yield "f"


def tree(container):
    for o in container:
        if isinstance(o, LTContainer):
            yield "B" if isinstance(o, LTTextBox) else "L" if isinstance(o, LTTextLine) else "("
            yield from tree(o)
            yield ")"
        elif isinstance(o, (LTChar, LTAnno)):
            yield ("C" if isinstance(o, LTChar) else "A") + hexed(o.get_text())
