"""pdfplumber's page classes with the compute-heavy members on the native engine."""

from collections.abc import Callable
from typing import Any

from pdfplumber import utils
from pdfplumber.page import CroppedPage as _CroppedPage
from pdfplumber.page import FilteredPage as _FilteredPage
from pdfplumber.page import Page as _Page
from pdfplumber.table import TableSettings

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._edges import EDGE_CACHES, EdgePage
from pdfminer_rs.pdfplumber._engine import DECLINES, NATIVE_ATTRS, STATS, Source, either, reason
from pdfminer_rs.pdfplumber._layout import hooks
from pdfminer_rs.pdfplumber._options import explicit_edges, text_word_options, word_options
from pdfminer_rs.pdfplumber._textmap import TextMap
from pdfminer_rs.pdfplumber.table import Table


class Page(EdgePage):
    def _edge_input(self) -> Any:
        state = self.__dict__
        if EDGE_CACHES.isdisjoint(state):
            if "_native_edges" not in state and (source := self._source()) is not None:
                self._native_edges = source
            if "_native_edges" in state:
                return self._native_edges.native
        return self.edges

    def _char_input(
        self, extra_attrs: list[str], need_dicts: bool = False
    ) -> tuple[_native.Chars, "Source | list[dict[str, Any]]"]:
        """The chars for a text function, and where their dicts are."""
        source = self._source()
        if source is not None and NATIVE_ATTRS.issuperset(extra_attrs):
            return source.native.chars(extra_attrs), self.chars if need_dicts else source
        dicts = self.chars
        return _native.chars_from_dicts(dicts, extra_attrs, False), dicts

    def extract_words(self, **kwargs: Any) -> list[dict[str, Any]]:
        return either(self._native_words, super().extract_words, kwargs)

    def _native_words(self, return_chars: bool = False, **kwargs: Any) -> list[dict[str, Any]]:
        options, extra_attrs = word_options(kwargs, final=True)
        chars, dicts = self._char_input(extra_attrs, need_dicts=bool(return_chars))
        if isinstance(dicts, Source):
            dicts = None
        return _native.extract_words(chars, options, extra_attrs, dicts, bool(return_chars))

    def _get_textmap(self, **kwargs: Any) -> Any:
        return either(self._native_textmap, super()._get_textmap, kwargs)

    def _native_textmap(self, **kwargs: Any) -> TextMap:
        full = {"layout_bbox": self.bbox}
        if "layout_width_chars" not in kwargs:
            full["layout_width"] = self.width
        if "layout_height_chars" not in kwargs:
            full["layout_height"] = self.height
        full.update(kwargs)
        words, extra_attrs = text_word_options(full)
        options = _native.TextMapOpts(full, words)
        chars, dicts = self._char_input(extra_attrs)
        native = _native.chars_to_textmap(chars, words, options)
        return TextMap(
            native,
            full.get("line_dir_render") or full.get("line_dir", "ttb"),
            full.get("char_dir_render") or full.get("char_dir", "ltr"),
            dicts if isinstance(dicts, Source) else list(dicts),
        )

    def extract_text_simple(self, **kwargs: Any) -> str:
        return either(self._native_text_simple, super().extract_text_simple, kwargs)

    def _native_text_simple(self, x_tolerance: Any = 3, y_tolerance: Any = 3) -> str:
        chars, _ = self._char_input([])
        return _native.extract_text_simple(chars, x_tolerance, y_tolerance)

    def find_tables(self, table_settings: Any = None) -> list[Any]:
        settings = TableSettings.resolve(table_settings)
        return either(self._native_tables, super().find_tables, {"table_settings": settings})

    def _native_tables(self, table_settings: TableSettings) -> list[Table]:
        strategies = (table_settings.vertical_strategy, table_settings.horizontal_strategy)
        edges = words = None
        if "text" in strategies:
            if self.extract_words.__func__ is not Page.extract_words:
                raise _native.NativeUnsupported("extract_words override")
            kwargs = dict(table_settings.text_settings or {})
            kwargs.pop("return_chars", None)
            options, extra_attrs = word_options(kwargs)
            words = (self._char_input(extra_attrs)[0], options)
        explicit = [explicit_edges(table_settings, o, self.bbox) for o in ("v", "h")]
        if any(s.startswith("lines") for s in strategies):
            edges = self._edge_input()
        tables = _native.find_tables(edges, words, *explicit, table_settings)
        return [Table(self, cells) for cells in tables]

    def crop(self, bbox: Any, relative: bool = False, strict: bool = True) -> "CroppedPage":
        return CroppedPage(self, bbox, relative=relative, strict=strict)

    def within_bbox(self, bbox: Any, relative: bool = False, strict: bool = True) -> "CroppedPage":
        return CroppedPage(
            self, bbox, relative=relative, strict=strict, crop_fn=utils.within_bbox
        )

    def outside_bbox(self, bbox: Any, relative: bool = False, strict: bool = True) -> "CroppedPage":
        return CroppedPage(
            self, bbox, relative=relative, strict=strict, crop_fn=utils.outside_bbox
        )

    def filter(self, test_function: Callable[[dict[str, Any]], bool]) -> "FilteredPage":
        return FilteredPage(self, test_function)

    def dedupe_chars(self, **kwargs: Any) -> "FilteredPage":
        return either(self._native_dedupe, self._original_dedupe, kwargs)

    def _native_dedupe(
        self, tolerance: Any = 1, extra_attrs: Any = ("fontname", "size")
    ) -> "FilteredPage":
        extra_attrs = list(extra_attrs or ())
        page = FilteredPage(self, lambda x: True)
        source = self._source()
        if source is not None and NATIVE_ATTRS.issuperset(extra_attrs):
            native = source.native.dedupe(tolerance, extra_attrs)
            page._native = Source(native, source.context, owner=source.owner, shared=source)
            return page
        dicts = self.chars
        kept = _native.dedupe_chars(_native.chars_from_dicts(dicts, extra_attrs, True), tolerance)
        page._objects = {**self.objects, "char": [dicts[i] for i in kept]}
        return page

    def _original_dedupe(self, **kwargs: Any) -> "FilteredPage":
        original = super().dedupe_chars(**kwargs)
        page = FilteredPage(self, original.filter_fn)
        page._objects = original._objects
        return page


class CroppedPage(Page, _CroppedPage):
    _MODES = (
        (utils.crop_to_bbox, "crop"),
        (utils.within_bbox, "within"),
        (utils.outside_bbox, "outside"),
    )

    def __init__(
        self,
        parent_page: _Page,
        crop_bbox: Any,
        crop_fn: Callable[..., Any] = utils.crop_to_bbox,
        relative: bool = False,
        strict: bool = True,
    ) -> None:
        if relative:
            o_x0, o_top, _, _ = parent_page.bbox
            x0, top, x1, bottom = crop_bbox
            crop_bbox = (x0 + o_x0, top + o_top, x1 + o_x0, bottom + o_top)
        _CroppedPage.__init__(self, parent_page, crop_bbox, crop_fn=crop_fn, strict=strict)
        self._crop_bbox = crop_bbox
        self._crop_mode = next((mode for fn, mode in self._MODES if fn is crop_fn), None)
        if self._crop_mode is not None:
            self._original_crop = self._crop_fn
            self._crop_fn = self._crop_dicts

    def _crop_dicts(self, objs: list[dict[str, Any]]) -> list[dict[str, Any]]:
        try:
            return _native.crop_dicts(objs, self._crop_bbox, self._crop_mode)
        except DECLINES as e:
            STATS.decline(reason(e))
            return self._original_crop(objs)

    def _load(self) -> Source | None:
        parent = self.parent_page
        if self._crop_mode is None or not isinstance(parent, Page):
            return None
        source = parent._source()
        if source is None:
            return None
        try:
            native = source.native.crop(self._crop_bbox, self._crop_mode)
        except DECLINES as e:
            self._native_declined = True
            STATS.decline(reason(e))
            return None
        owner = None if self._crop_mode == "crop" else source.owner
        return Source(native, source.context, owner=owner)


class FilteredPage(Page, _FilteredPage):
    def __init__(self, parent_page: _Page, filter_fn: Callable[[dict[str, Any]], bool]) -> None:
        _FilteredPage.__init__(self, parent_page, filter_fn)

    def _load(self) -> None:
        """The filter needs the parent's dicts."""


Page._hooks = hooks(Page)
