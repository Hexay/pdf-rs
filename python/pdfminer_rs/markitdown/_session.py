"""`open_pdf` and `extract_text` of markitdown's converter_utils/_pdf.py for one conversion.

The budgets of _pdf_limits.py are charged as the original would: every char of every pass, before
the page's text is used, although the native engine renders each page only once.
"""

import io
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from functools import cache
from types import ModuleType
from typing import Any, BinaryIO

from pdfminer.layout import LAParams
from pdfminer.pdfinterp import PDFPageInterpreter, PDFResourceManager

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber import PDF, Page
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, reason
from pdfminer_rs.pdfplumber._lazy import LazyPdf

_CHAR_LIMIT = "char limit"


def _render(budget: Any, render: Callable[[int], _native.ObjectSet]) -> _native.ObjectSet:
    """`render(max_chars)`, charged to the budget like a pass of `_BoundedCharacters`."""
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    try:
        native = render(min(per_page, total))
    except _native.NativeUnsupported as e:
        if str(e) == _CHAR_LIMIT:
            _exceed(budget, per_page <= total)
        raise
    budget.characters += native.char_count
    return native


def _exceed(budget: Any, per_page: bool) -> None:
    scope = "per-page" if per_page else "total"
    budget.fail(f"PDF {scope} character limit exceeded")


def _charge(budget: Any, chars: int) -> None:
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    if chars > min(per_page, total):
        _exceed(budget, per_page <= total)
    budget.characters += chars


class _ChargedPage(Page):
    """Charges native layouts; `layout` is markitdown's bounded one, see `_document_class`."""

    def _native_layout(self, normalize: Any, max_chars: int | None = None) -> _native.ObjectSet:
        layout = super()._native_layout
        budget = self.pdf._session.limits.pdf_budget()
        return _render(budget, lambda limit: layout(normalize, limit))

    def extract_text(self, **kwargs: Any) -> str:
        """Only called for pages without a form, whose text the prose pass may need."""
        text = super().extract_text(**kwargs)
        self.pdf._session.remember(self)
        return text

    def close(self) -> None:
        self.pdf._session.page_closed(self)
        super().close()


@cache
def _document_class(original: ModuleType) -> type[PDF]:
    class BoundedPage(_ChargedPage, original._BoundedPage):
        _hooks = {**Page._hooks, "layout": original._BoundedPage.layout}

    class BoundedPDF(PDF, original._BoundedPDF):
        _page_class = BoundedPage
        _session: "Session"

    return BoundedPDF


class Session:
    def __init__(self, original: ModuleType, limits: ModuleType) -> None:
        """`original` is converter_utils/_pdf.py and `limits` is _pdf_limits.py."""
        self.original = original
        self.limits = limits
        self._lazy: LazyPdf | None = None
        self._laparams = LAParams()
        # Page index -> (char count, TextConverter output).
        self._texts: dict[int, tuple[int, str]] = {}
        self._prose = True

    @contextmanager
    def open_pdf(self, stream: io.BytesIO) -> Iterator[PDF]:
        with self.limits.pdf_context(), _document_class(self.original).open(stream) as document:
            document._session = self
            self._lazy = document._lazy
            yield document

    def remember(self, page: _ChargedPage) -> None:
        source = page._source()
        if self._prose and source is not None and page._native_index is not None:
            try:
                text = _native.converter_text(source.native, self._laparams)
            except DECLINES as e:
                STATS.decline(reason(e))
            else:
                self._texts[page._native_index] = (source.native.char_count, text)

    def page_closed(self, page: _ChargedPage) -> None:
        """A form page means that the prose pass will not run."""
        if page._native_index not in self._texts:
            self._prose = False
            self._texts.clear()

    def extract_text(self, stream: BinaryIO) -> str:
        lazy = self._lazy
        if lazy is None:
            return self.original.extract_text(stream)
        with self.limits.pdf_context(), self.limits.PdfTextBuffer() as output:
            for index in range(lazy.native.page_count):
                output.write(self._page_text(lazy, index))
            return output.getvalue()

    def _page_text(self, lazy: LazyPdf, index: int) -> str:
        budget = self.limits.pdf_budget()
        known = self._texts.get(index)
        if known is not None:
            _charge(budget, known[0])
            return known[1]
        geometry = (0, 0, 0, 0)
        try:
            native = _render(
                budget,
                lambda limit: _native.plumber_layout(
                    lazy.native, index, index + 1, None, geometry, None, limit
                ),
            )
        except DECLINES as e:
            STATS.decline(reason(e))
            return self._original_page_text(lazy, index)
        try:
            return _native.converter_text(native, self._laparams)
        except DECLINES as e:
            STATS.decline(reason(e))
            # The original charges the page again.
            budget.characters -= native.char_count
            return self._original_page_text(lazy, index)

    def _original_page_text(self, lazy: LazyPdf, index: int) -> str:
        manager = PDFResourceManager()
        with io.StringIO() as output:
            converter = self.original._BoundedTextConverter
            device = converter(manager, output, laparams=self._laparams)
            PDFPageInterpreter(manager, device).process_page(lazy.page(index))
            return output.getvalue()
