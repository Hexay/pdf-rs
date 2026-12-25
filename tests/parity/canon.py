"""Exact textual form of everything the two implementations return.

`repr` is the workhorse: it is one-to-one for ints, bools, strings and floats (shortest
round-trip digits, so 1, 1.0, True, 0.0 and -0.0 all differ) and keeps dict order and the
list/tuple distinction. Only objects that are not plain data need code here. Memory addresses
are the one thing scrubbed.
"""

import hashlib
import re
from collections.abc import Iterable, Iterator
from typing import Any

from pdfminer.layout import LTContainer, LTItem, LTLayoutContainer, LTTextBox
from pdfminer.pdfcolor import PDFColorSpace
from pdfminer.pdfinterp import PDFGraphicState
from pdfminer.pdftypes import PDFObjRef, PDFStream
from pdfminer.psparser import PSLiteral

SERIAL = "_parity_serial"
_SCALARS = (int, float, str, bytes, bool, type(None))
_ADDRESS = re.compile(r"0x[0-9A-Fa-f]{6,}")
_FILE_NAME = re.compile(r"name=(['\"]).*?\1")
# Inline images are named str(id(stream)).
_ID_NAME = re.compile(r"\d{9,}")
_ID_NAME_XML = re.compile(rb'(<figure name=")\d{9,}"')
_MAX_DECODE = 200_000


def digest(items: Iterable[str]) -> str:
    joined = "\x1e\n".join(items).encode("utf-8", "surrogatepass")
    return hashlib.blake2b(joined, digest_size=10).hexdigest()


def scrub(text: str) -> str:
    return _FILE_NAME.sub("name=?", _ADDRESS.sub("0x?", text))


def _bytes_digest(data: Any) -> str:
    if not isinstance(data, bytes):
        return repr(type(data))
    return f"{len(data)}:{hashlib.blake2b(data, digest_size=10).hexdigest()}"


def _decoded(x: PDFStream) -> str:
    if x.rawdata is not None and len(x.rawdata) > _MAX_DECODE:
        return "skipped"
    before = x.data, x.rawdata
    try:
        return _bytes_digest(x.get_data())
    except Exception as e:  # noqa: BLE001
        return exception(e)
    finally:
        # Decoding replaces rawdata, and the same stream can come up again on a later page.
        x.data, x.rawdata = before


def exception(e: BaseException) -> str:
    kind = f"{type(e).__module__}.{type(e).__qualname__}"
    if isinstance(e, RecursionError):
        return kind  # the message depends on which call hit the limit
    if len(e.args) == 1 and isinstance(e.args[0], BaseException):
        return f"{kind}({exception(e.args[0])})"
    return f"{kind}: {scrub(str(e))}"


class Canon:
    """Keep one instance per page: objects are memoised by address while the page lives."""

    def __init__(self) -> None:
        self._memo: dict[int, tuple[Any, str]] = {}

    def _remembered(self, x: Any) -> str:
        known = self._memo.get(id(x))
        if known is None:
            known = self._memo[id(x)] = (x, self._object(x))
        return known[1]

    def _object(self, x: Any) -> str:
        if isinstance(x, PDFStream):
            raw = _bytes_digest(x.rawdata) if x.data is None else "decoded"
            return (
                f"<stream {x.objid!r} {x.genno!r} raw={raw} data={_decoded(x)} "
                f"attrs={self(x.attrs)}>"
            )
        if isinstance(x, PDFGraphicState):
            return "<gstate " + self(vars(x)) + ">"
        if isinstance(x, PDFColorSpace):
            return f"<colorspace {x.name!r} {x.ncomponents!r}>"
        if isinstance(x, (PDFObjRef, PSLiteral)):
            return f"<{type(x).__name__} {x!r}>"
        if isinstance(x, BaseException):
            return f"<{exception(x)}>"
        return f"<{type(x).__module__}.{type(x).__qualname__} {scrub(repr(x))}>"

    def __call__(self, x: Any) -> str:
        """Canonical form of any value."""
        kind = type(x)
        if kind in _SCALARS:
            return repr(x)
        if kind is list:
            return "[" + ", ".join(map(self, x)) + "]"
        if kind is tuple:
            return "(" + ", ".join(map(self, x)) + ("," if len(x) == 1 else "") + ")"
        if kind is dict:
            return "{" + ", ".join(f"{self(k)}: {self(v)}" for k, v in x.items()) + "}"
        return self._remembered(x)

    def record(self, x: Any) -> str:
        """Same information as calling it, at C speed for plain data. Every object repr that
        needs care contains "<", so its absence proves the repr is already canonical."""
        if type(x) not in (dict, list, tuple):
            return self(x)
        text = repr(x)
        return self(x) if "<" in text else text

    def plumber_object(self, x: dict[str, Any]) -> str:
        if _ID_NAME.fullmatch(str(x.get("name"))):
            x = {**x, "name": "inline"}
        return self.record(x)

    def layout(self, item: LTItem, depth: int = 0) -> Iterator[str]:
        """One line per node, in document order; then one line per text group."""
        fields = dict(vars(item))
        fields.pop(SERIAL, None)
        groups = fields.get("groups")
        if groups is not None:
            fields["groups"] = len(groups)
        children = fields.get("_objs", ())
        if isinstance(item, LTContainer):
            fields["_objs"] = len(children)
        for name in ("graphicstate", "ncs", "stream"):
            if name in fields:
                fields[name] = self(fields[name])
        if _ID_NAME.fullmatch(str(fields.get("name"))):
            fields["name"] = "inline"
        yield f"{depth} {type(item).__name__} {self.record(fields)}"
        for child in children:
            yield from self.layout(child, depth + 1)
        if isinstance(item, LTLayoutContainer) and groups is not None:
            for group in groups:
                yield from self._group(group, depth)

    def _group(self, root: Any, depth: int) -> Iterator[str]:
        stack = [(root, depth)]  # groups can nest deeper than the recursion limit
        while stack:
            node, depth = stack.pop()
            if isinstance(node, LTTextBox):
                yield f"{depth} group-member {node.index!r}"
                continue
            fields = {k: v for k, v in vars(node).items() if k != SERIAL}
            fields["_objs"] = len(node._objs)
            yield f"{depth} {type(node).__name__} {self.record(fields)}"
            stack.extend((child, depth + 1) for child in reversed(node._objs))


def text_lines(text: Any) -> list[str]:
    """A string result as items. The first item records the type."""
    if type(text) is not str:
        return [f"{type(text).__name__}", repr(text)]
    return ["str", *text.split("\n")]


def output_lines(data: bytes) -> list[str]:
    data = _ID_NAME_XML.sub(rb'\1inline"', data)
    return data.decode("utf-8", "surrogateescape").split("\n")
