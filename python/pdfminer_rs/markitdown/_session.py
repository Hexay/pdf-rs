"""`open_pdf` and `extract_text` of markitdown's converter_utils/_pdf.py for one conversion.

The budgets of _pdf_limits.py are charged as the original would: every char of every pass, before
the page's text is used, although the native engine renders each page only once.
"""

import io
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from typing import Any, BinaryIO

from markitdown._pdf_limits import PdfTextBuffer, pdf_budget, pdf_context
from markitdown.converter_utils import _pdf as original
from pdfminer.layout import LAParams
from pdfminer.pdfinterp import PDFPageInterpreter, PDFResourceManager

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber import PDF, Page
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, reason
from pdfminer_rs.pdfplumber._lazy import LazyPdf

_CHAR_LIMIT = "char limit"


def _render(render: Callable[[int], _native.ObjectSet]) -> _native.ObjectSet:
    """`render(max_chars)`, charged to the budget like a pass of `_BoundedCharacters`."""
    budget = pdf_budget()
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    try:
        native = render(min(per_page, total))
    except _native.NativeUnsupported as e:
        if str(e) == _CHAR_LIMIT:
            _exceed(per_page <= total)
        raise
    budget.characters += native.char_count
    return native


def _exceed(per_page: bool) -> None:
    scope = "per-page" if per_page else "total"
    pdf_budget().fail(f"PDF {scope} character limit exceeded")


def _charge(chars: int) -> None:
    budget = pdf_budget()
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    if chars > min(per_page, total):
        _exceed(per_page <= total)
    budget.characters += chars


class _BoundedPage(Page, original._BoundedPage):
    """Charges native layouts; `layout` is markitdown's bounded one."""

    _hooks = {**Page._hooks, "layout": original._BoundedPage.layout}

    def _native_layout(self, normalize: Any, max_chars: int | None = None) -> _native.ObjectSet:
        return _render(lambda limit: super(_BoundedPage, self)._native_layout(normalize, limit))

    def extract_text(self, **kwargs: Any) -> str:
        """Only called for pages without a form, whose text the prose pass may need."""
        text = super().extract_text(**kwargs)
        self.pdf._session.remember(self)
        return text

    def close(self) -> None:
        self.pdf._session.page_closed(self)
        super().close()


class _BoundedPDF(PDF, original._BoundedPDF):
    _page_class = _BoundedPage
    _session: "Session"


class Session:
    def __init__(self) -> None:
        self._lazy: LazyPdf | None = None
        self._laparams = LAParams()
        # Page index -> (char count, TextConverter output).
        self._texts: dict[int, tuple[int, str]] = {}
        self._prose = True

    @contextmanager
    def open_pdf(self, stream: io.BytesIO) -> Iterator[PDF]:
        with pdf_context(), _BoundedPDF.open(stream) as document:
            document._session = self
            self._lazy = document._lazy
            yield document

    def remember(self, page: _BoundedPage) -> None:
        source = page._source()
        if self._prose and source is not None and page._native_index is not None:
            try:
                text = _native.converter_text(source.native, self._laparams)
            except DECLINES as e:
                STATS.decline(reason(e))
            else:
                self._texts[page._native_index] = (source.native.char_count, text)

    def page_closed(self, page: _BoundedPage) -> None:
        """A form page means that the prose pass will not run."""
        if page._native_index not in self._texts:
            self._prose = False
            self._texts.clear()

    def extract_text(self, stream: BinaryIO) -> str:
        lazy = self._lazy
        if lazy is None:
            return original.extract_text(stream)
        with pdf_context(), PdfTextBuffer() as output:
            for index in range(lazy.native.page_count):
                output.write(self._page_text(lazy, index))
            return output.getvalue()

    def _page_text(self, lazy: LazyPdf, index: int) -> str:
        known = self._texts.get(index)
        if known is not None:
            _charge(known[0])
            return known[1]
        geometry = (0, 0, 0, 0)
        try:
            native = _render(
                lambda limit: _native.plumber_layout(
                    lazy.native, index, index + 1, None, geometry, None, limit
                )
            )
        except DECLINES as e:
            STATS.decline(reason(e))
            return self._original_page_text(lazy, index)
        try:
            return _native.converter_text(native, self._laparams)
        except DECLINES as e:
            STATS.decline(reason(e))
            # The original charges the page again.
            pdf_budget().characters -= native.char_count
            return self._original_page_text(lazy, index)

    def _original_page_text(self, lazy: LazyPdf, index: int) -> str:
        manager = PDFResourceManager()
        with io.StringIO() as output:
            device = original._BoundedTextConverter(manager, output, laparams=self._laparams)
            PDFPageInterpreter(manager, device).process_page(lazy.page(index))
            return output.getvalue()
