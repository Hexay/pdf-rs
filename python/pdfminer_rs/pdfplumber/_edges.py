"""`rect_edges`, `curve_edges` and `edges` with the dicts made natively."""

from collections.abc import Callable
from typing import Any

from pdfplumber import utils
from pdfplumber.container import Container

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, reason
from pdfminer_rs.pdfplumber._layout import LayoutPage

EDGE_CACHES = {"_edges", "_rect_edges", "_curve_edges"}
_ORIGINALS = {name: getattr(Container, name) for name in ("rect_edges", "curve_edges", "edges")}


def _patched(name: str) -> bool:
    return getattr(Container, name) is not _ORIGINALS[name]


def _convert(
    native: Callable[..., Any], original: Callable[..., Any], objs: Any
) -> list[dict[str, Any]]:
    if original.__module__.startswith("pdfplumber."):
        try:
            return native(objs)
        except DECLINES as e:
            STATS.decline(reason(e))
    edges = [original(obj) for obj in objs]
    return edges if original is utils.line_to_edge else [e for group in edges for e in group]


def _line_edges(lines: Any) -> list[dict[str, Any]]:
    return _convert(_native.line_edges, utils.line_to_edge, lines)


def _rect_edges(rects: Any) -> list[dict[str, Any]]:
    return _convert(_native.rect_edges, utils.rect_to_edges, rects)


def _curve_edges(curves: Any) -> list[dict[str, Any]]:
    return _convert(_native.curve_edges, utils.curve_to_edges, curves)


class EdgePage(LayoutPage):
    def _fill_edges(self) -> None:
        source = self.__dict__.pop("_native_edges", None)
        if source is not None and "_edges" not in self.__dict__:
            objects = source.fresh()
            self._rect_edges = _rect_edges(objects.get("rect", []))
            self._curve_edges = _curve_edges(objects.get("curve", []))
            self._edges = _line_edges(objects.get("line", [])) + self._rect_edges + self._curve_edges

    def flush_cache(self, properties: list[str] | None = None) -> None:
        names = list(self.cached_properties if properties is None else properties)
        if EDGE_CACHES.issubset(names):
            self.__dict__.pop("_native_edges", None)
        elif not EDGE_CACHES.isdisjoint(names):
            # The lists that are not flushed keep their present values.
            self._fill_edges()
        super().flush_cache(names)

    @property
    def rect_edges(self) -> list[dict[str, Any]]:
        self._fill_edges()
        if "_rect_edges" not in self.__dict__:
            if _patched("rect_edges"):
                return super().rect_edges
            self._rect_edges = _rect_edges(self.rects)
        return self._rect_edges

    @property
    def curve_edges(self) -> list[dict[str, Any]]:
        self._fill_edges()
        if "_curve_edges" not in self.__dict__:
            if _patched("curve_edges"):
                return super().curve_edges
            self._curve_edges = _curve_edges(self.curves)
        return self._curve_edges

    @property
    def edges(self) -> list[dict[str, Any]]:
        self._fill_edges()
        if "_edges" not in self.__dict__:
            if _patched("edges"):
                return super().edges
            self._edges = _line_edges(self.lines) + self.rect_edges + self.curve_edges
        return self._edges
