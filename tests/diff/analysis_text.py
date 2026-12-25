"""Text forms shared with crates/pdf-layout/examples/diff_analysis.rs: cases and analysed trees."""

import struct

from pdfminer.layout import LTAnno, LTChar, LTCurve, LTFigure, LTImage, LTTextBox
from pdfminer.layout import LTTextBoxVertical, LTTextGroupTBRL, LTTextLine, LTTextLineVertical


def put_num(v):
    return f"i{int(v)}" if isinstance(v, int) else "f%x" % struct.unpack("<Q", struct.pack("<d", v))


def put_rect(r):
    return " ".join(map(put_num, r))


def show_line(line, chars, out):
    out.append("LV" if isinstance(line, LTTextLineVertical) else "LH")
    out.append(put_rect(line.bbox))
    for o in line:
        if isinstance(o, LTAnno):
            out.append({" ": "s", "\n": "n"}[o.get_text()])
        else:
            out.append(str(chars[id(o)]))


def show_group(g, out):
    if isinstance(g, LTTextBox):
        out.append(f"B{g.index}")
        return
    out.append("( V" if isinstance(g, LTTextGroupTBRL) else "( H")
    out.append(put_rect(g.bbox))
    for child in g:
        show_group(child, out)
    out.append(")")


def show(obj, chars, out):
    """`chars` maps id(container) to {id(char): index}, taken before analysis."""
    own = chars[id(obj)]
    out.append("{")
    for o in obj:
        if isinstance(o, LTChar):
            out.append(f"C{own[id(o)]}")
        elif isinstance(o, (LTCurve, LTImage)):
            out.append(f"O{o.position}")
        elif isinstance(o, LTFigure):
            out.append(f"F{o.position}")
            show(o, chars, out)
        elif isinstance(o, LTTextBox):
            out.append(f"T{'V' if isinstance(o, LTTextBoxVertical) else 'H'}{o.index}")
            out.append(put_rect(o.bbox))
            for line in o:
                show_line(line, own, out)
        else:
            assert isinstance(o, LTTextLine)
            out.append("E")
            show_line(o, own, out)
    if obj.groups is None:
        out.append("N")
    else:
        out.append("G")
        for g in obj.groups:
            show_group(g, out)
    out.append("}")


def encode(case):
    params, container = case
    *margins, flow, vertical, all_texts = params
    out = [put_num(v) for v in margins]
    out += ["N" if flow is None else put_num(flow), str(int(vertical)), str(int(all_texts))]
    encode_container(container, out)
    return " ".join(out)


def encode_container(container, out):
    bbox, items = container
    out += [put_rect(bbox), str(len(items))]
    for item in items:
        out.append(item[0])
        if item[0] == "C":
            out += [put_rect(item[1]), "x" + item[2].encode().hex()]
        elif item[0] == "F":
            encode_container(item[1], out)
