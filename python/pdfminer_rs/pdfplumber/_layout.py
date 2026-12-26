"""When a page may use the native layout, and the objects that come from it."""

import unicodedata
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from functools import lru_cache, partial
from typing import Any

from pdfplumber.page import Page as _Page

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, Source, reason

# Members whose results the native layout stands in for. Overriding one turns it off.
_HOOKED = (
    "chars curve_edges curves edges height iter_layout_objects layout lines objects "
    "parse_objects point2coord process_object rect_edges rects"
).split()


def hooks(cls: type) -> dict[str, Any]:
    def known(member: Any) -> Any:
        module = getattr(member, "fget", member).__module__
        return member if module.startswith(("pdfplumber.", "pdfminer_rs.")) else None

    return {name: known(getattr(cls, name)) for name in _HOOKED}


class LayoutPage(_Page):
    """State beyond the original's: `_native`, the page's `Source`; `_native_edges`, the source
    whose edges stand for an `_edges` cache the original would have filled by now."""

    _hooks: dict[str, Any] = {}
    # Position in the document; None for a page built from someone else's PDFPage.
    _native_index: int | None = None
    # The native layout failed; it always will.
    _native_declined = False
    _native_done = False

    def _source(self) -> Source | None:
        """The native objects while they still are what the original's dicts would hold."""
        state = self.__dict__
        if "_objects" in state:
            return None
        source = state.get("_native")
        if source is None:
            hooks = self._hooks
            if (
                "_layout" in state
                or self._native_declined
                or not hooks.keys().isdisjoint(state)
                or any(getattr(type(self), name) is not hook for name, hook in hooks.items())
            ):
                return None
            source = self._load()
            if source is None:
                return None
            self._native = source
        return source if source.clean else None

    def _load(self) -> Source | None:
        lazy = getattr(self.pdf, "_lazy", None)
        index = self._native_index
        if lazy is None or index is None or self.pdf.doc is not lazy.document:
            return None
        if lazy.closed and not self._native_done:
            return None
        if not lazy.unchanged(index, self.page_obj):
            return None
        norm = self.pdf.unicode_norm
        normalize = None if norm is None else partial(unicodedata.normalize, norm)
        try:
            native = self._native_layout(normalize)
        except DECLINES as e:
            self._native_declined = True
            STATS.decline(reason(e))
            STATS.add(fallback_pages=1)
            return None
        STATS.add(native_pages=1)
        self._native_done = True
        return Source(native, (lazy.native, self.page_number, normalize))

    def _native_layout(
        self, normalize: Callable[[str], str] | None, max_chars: int | None = None
    ) -> _native.ObjectSet:
        x0, top, _, _ = self.mediabox
        return _native.plumber_layout(
            self.pdf._lazy.native,
            self._native_index,
            self.page_number,
            self.pdf.laparams,
            (self.height, x0, top, self.initial_doctop),
            normalize,
            max_chars,
        )

    def __getattr__(self, name: str) -> Any:
        """What `_detach` took away, and `_layout`, which the original leaves behind once it has read
        a page."""
        state = self.__dict__
        if name == "root_page" and "page_obj" in state:
            return self
        if name == "get_textmap" and "page_obj" in state:
            self.get_textmap = lru_cache()(self._get_textmap)
            return self.get_textmap
        if (
            name != "_layout"
            or self._native_index is None
            or "_native" not in state
            or "_layout_pending" in state
        ):
            raise AttributeError(f"{type(self).__name__!r} object has no attribute {name!r}")
        with self._without_layout():
            return self.layout

    def close(self) -> None:
        super().close()
        self._detach()

    def _detach(self) -> None:
        """Drops the page's references to itself, so that it can go without the collector."""
        state = self.__dict__
        cached = state.get("get_textmap")
        ours = getattr(cached, "__wrapped__", None) == self._get_textmap
        if ours and not cached.cache_info().currsize:
            del state["get_textmap"]
        if state.get("root_page") is self:
            del state["root_page"]

    @contextmanager
    def _without_layout(self) -> Iterator[None]:
        """For code that only asks whether `_layout` exists, as `layout` and `flush_cache` do."""
        self._layout_pending = True
        try:
            yield
        finally:
            del self._layout_pending

    @property
    def objects(self) -> dict[str, list[dict[str, Any]]]:
        state = self.__dict__
        if "_objects" not in state:
            source = state.get("_native") or self._source()
            if source is None:
                return super().objects
            self._objects = source.objects()
        return self._objects

    @property
    def annots(self) -> list[dict[str, Any]]:
        lazy = getattr(self.pdf, "_lazy", None)
        index = getattr(self.root_page, "_native_index", None)
        if lazy is None or index is None:
            return super().annots
        with lazy.annotated(index, self.page_obj):
            return super().annots

    def flush_cache(self, properties: list[str] | None = None) -> None:
        with self._without_layout():
            super().flush_cache(properties)
        names = self.cached_properties if properties is None else properties
        if "_objects" in names:
            self.__dict__.pop("_native", None)
