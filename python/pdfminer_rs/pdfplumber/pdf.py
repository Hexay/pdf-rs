"""`PDF` that parses the file natively and leaves pdfminer's own objects to be made on demand."""

import logging
import pathlib
from collections.abc import Iterator
from typing import Any

from pdfminer.layout import LAParams
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfinterp import PDFResourceManager
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser
from pdfminer.pdftypes import PDFException, PDFObjRef
from pdfplumber.page import Page as _Page
from pdfplumber.pdf import PDF as _PDF
from pdfplumber.utils import resolve_and_decode
from pdfplumber.utils.exceptions import PdfminerException

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, reason
from pdfminer_rs.pdfplumber._lazy import LazyPdf
from pdfminer_rs.pdfplumber.page import Page

logger = logging.getLogger("pdfplumber.pdf")

_PAGE_MEMBERS = (_Page.__init__, _Page.close, Page.__init__, Page.close)


def _reaches_dict(value: Any) -> bool:
    """Whether `resolve_and_decode` would change a dict of the document, maybe one of its pages."""
    if isinstance(value, PDFObjRef):
        value = value.resolve()
    if isinstance(value, list):
        return any(map(_reaches_dict, value))
    return isinstance(value, dict)


def _open_native(stream: Any, password: str) -> LazyPdf | None:
    try:
        stream.seek(0)
        native = _native.NativeDocument(stream.read(), password)
        if any(_reaches_dict(v) for info in _native.document_info(native) for v in info.values()):
            raise _native.NativeUnsupported("metadata holds a dict")
        return LazyPdf(native, stream, password)
    except (*DECLINES, OSError, RecursionError, PDFException) as e:
        STATS.decline(reason(e))
        STATS.add(fallback=1)
        return None


class PDF(_PDF):
    _page_class: type[Page] = Page

    # The original's constructor, except for where the document and its info come from.
    def __init__(
        self,
        stream: Any,
        stream_is_external: bool = False,
        path: pathlib.Path | None = None,
        pages: list[int] | tuple[int] | None = None,
        laparams: dict[str, Any] | None = None,
        password: str | None = None,
        strict_metadata: bool = False,
        unicode_norm: str | None = None,
        raise_unicode_errors: bool = True,
    ) -> None:
        self.stream = stream
        self.stream_is_external = stream_is_external
        self.path = path
        self.pages_to_parse = pages
        self.laparams = None if laparams is None else LAParams(**laparams)
        self.password = password
        self.unicode_norm = unicode_norm
        self.raise_unicode_errors = raise_unicode_errors

        self._lazy = _open_native(stream, password or "")
        if self._lazy is None:
            try:
                self.doc = PDFDocument(PDFParser(stream), password=password or "")
            except Exception as e:
                raise PdfminerException(e)
            infos = self.doc.info
        else:
            self.doc = self._lazy.document
            infos = _native.document_info(self._lazy.native)
        self.rsrcmgr = PDFResourceManager()
        self.metadata = {}

        for info in infos:
            self.metadata.update(info)
        for k, v in self.metadata.items():
            try:
                self.metadata[k] = resolve_and_decode(v)
            except Exception as e:
                if strict_metadata:
                    raise
                logger.warning(
                    f'[WARNING] Metadata key "{k}" could not be parsed due to exception: {e}'
                )

    def _iter_pages(self) -> Iterator[tuple[int | None, PDFPage]]:
        if self._lazy is not None:
            for index in range(self._lazy.native.page_count):
                yield index, self._lazy.page(index)
            return
        pages = PDFPage.create_pages(self.doc)
        while True:
            try:
                page = next(pages)
            except StopIteration:
                return
            except Exception as e:
                raise PdfminerException(e)
            yield None, page

    def close(self) -> None:
        """The original makes all pages anew here, to close them; ours wait until somebody looks."""
        state = self.__dict__
        remade = "_pages" in state or "_pages_pending" in state
        if not remade or self._lazy is None or not self._plain_pages():
            super().close()
            return
        for page in state.get("_pages", ()):
            if isinstance(page, Page):
                page._detach()
        self.flush_cache()
        self._pages_pending = True
        if not self.stream_is_external:
            self.stream.close()

    def _plain_pages(self) -> bool:
        members = (_Page.__init__, _Page.close, Page.__init__, Page.close)
        return members == _PAGE_MEMBERS and self._page_class is Page and type(self).pages is PDF.pages

    def flush_cache(self, properties: list[str] | None = None) -> None:
        if properties is None or "_pages" in properties:
            self.__dict__.pop("_pages_pending", None)
        super().flush_cache(properties)

    def __getattr__(self, name: str) -> Any:
        if name == "_pages" and "_pages_pending" in self.__dict__:
            return self.pages
        raise AttributeError(f"{type(self).__name__!r} object has no attribute {name!r}")

    @property
    def pages(self) -> list[Page]:
        if "_pages" in self.__dict__:
            return self._pages
        self.__dict__.pop("_pages_pending", None)
        doctop = 0
        wanted = self.pages_to_parse
        self._pages: list[Page] = []
        for i, (index, page_obj) in enumerate(self._iter_pages()):
            page_number = i + 1
            if wanted is not None and page_number not in wanted:
                continue
            page = self._page_class(
                self, page_obj, page_number=page_number, initial_doctop=doctop
            )
            if index is not None:
                self._lazy.release(page_obj)
                page._native_index = index
            self._pages.append(page)
            doctop += page.height
        return self._pages
