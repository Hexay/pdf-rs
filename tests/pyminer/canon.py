"""Canonical form of layout trees: exact types, float bits, attribute order and object sharing."""

import hashlib
from typing import Any

from pdfminer.layout import LTContainer, LTFigure, LTImage, LTItem, LTLayoutContainer, LTTextBox
from pdfminer.pdfcolor import PREDEFINED_COLORSPACE, PDFColorSpace
from pdfminer.pdfinterp import PDFGraphicState
from pdfminer.pdftypes import PDFObjRef, PDFStream
from pdfminer.psparser import LIT, PSLiteral


def _digest(data: bytes | None) -> Any:
    return data and (len(data), hashlib.sha256(data).hexdigest())


def _stream_data(stream: PDFStream) -> Any:
    try:
        return _digest(stream.get_data())
    except Exception as e:
        return type(e).__name__, str(e)


def _is_inline(item: Any) -> bool:
    return isinstance(item, LTImage) and item.stream.objid is None


def _name(item: Any) -> Any:
    """Inline images are named after `id(stream)`; check that and drop the address."""
    if isinstance(item, LTFigure) and item._objs and _is_inline(item._objs[0]):
        item = item._objs[0]
    if _is_inline(item):
        return "inline", item.name == str(id(item.stream))
    return item.name


def _layout(item: LTItem, boxes: dict[int, int]) -> Any:
    if isinstance(item, LTLayoutContainer):
        boxes = {id(o): i for i, o in enumerate(item._objs) if isinstance(o, LTTextBox)}
    attrs = []
    for key, value in vars(item).items():
        if key == "name":
            value = _name(item)
        elif key == "groups" and value is not None:
            value = [_group(g, boxes) for g in value]
        else:
            value = canon(value)
        attrs.append((key, value))
    return type(item).__name__, attrs


def _group(node: Any, boxes: dict[int, int]) -> Any:
    if id(node) in boxes:
        return "box", boxes[id(node)]
    assert isinstance(node, LTContainer), node
    attrs = [(k, canon(v)) for k, v in vars(node).items() if k != "_objs"]
    return type(node).__name__, list(vars(node)), attrs, [_group(c, boxes) for c in node._objs]


def canon(x: Any) -> Any:
    if x is None or type(x) in (int, str, bytes, bool):
        return type(x).__name__, x
    if type(x) is float:
        return "float", x.hex()
    if type(x) in (tuple, list):
        return type(x).__name__, [canon(v) for v in x]
    if type(x) is dict:
        return "dict", [(k, canon(v)) for k, v in x.items()]
    if isinstance(x, LTItem):
        return _layout(x, {})
    if isinstance(x, PDFStream):
        raw = _digest(x.rawdata), x.data is None, x.decipher is None
        return "stream", x.objid, x.genno, list(vars(x)), canon(x.attrs), raw, _stream_data(x)
    if isinstance(x, PDFObjRef):
        return "ref", list(vars(x)), x.objid
    if isinstance(x, PSLiteral):
        return "literal", x.name, LIT(x.name) is x
    if isinstance(x, PDFColorSpace):
        return "colorspace", list(vars(x).items()), PREDEFINED_COLORSPACE.get(x.name) is x
    if isinstance(x, PDFGraphicState):
        return "gstate", [(k, canon(v)) for k, v in vars(x).items()]
    raise TypeError(f"unexpected {type(x)}")


def difference(a: Any, b: Any, path: str = "") -> str | None:
    """Path and values of the first difference."""
    if type(a) is type(b) and isinstance(a, (list, tuple)):
        for i, (x, y) in enumerate(zip(a, b, strict=False)):
            found = difference(x, y, f"{path}/{i}")
            if found:
                return found
        return None if len(a) == len(b) else f"{path}: {len(a)} != {len(b)} items"
    return None if a == b else f"{path}: {a!r:.200} != {b!r:.200}"
