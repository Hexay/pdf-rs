"""pdfminer's own document and page objects, parsed only when somebody looks at them.

Once filled they are plain `PDFDocument` and `PDFPage` instances, class included.
"""

import io
import threading
import weakref
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from typing import Any

from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser

from pdfminer_rs import _native


class _Lazy:
    """Fills itself on the first access to anything but methods and class attributes.

    `fill(self)` is False while the calling thread is itself inside the fill.
    """

    def __init__(self, fill: Callable[[Any], bool]) -> None:
        self.__dict__["_fill"] = fill

    def __getattr__(self, name: str) -> Any:
        fill = self.__dict__.get("_fill")
        if name.startswith("__") or (fill is not None and not fill(self)):
            raise AttributeError(f"{type(self).__name__!r} object has no attribute {name!r}")
        return object.__getattribute__(self, name)

    def __setattr__(self, name: str, value: Any) -> None:
        fill = self.__dict__.get("_fill")
        if fill is not None:
            fill(self)
        object.__setattr__(self, name, value)


class LazyDocument(_Lazy, PDFDocument):
    pass


class LazyPage(_Lazy, PDFPage):
    pass


class _Source:
    """The file, as the lazy document and the lazy pages need it.

    Neither this nor `LazyPdf` may refer back to an object that is still lazy: such a cycle would
    keep the whole file in memory until the next full garbage collection.
    """

    def __init__(self, native: _native.NativeDocument, stream: Any, password: str) -> None:
        self.native = native
        self.stream = stream
        self.password = password
        self.lock = threading.RLock()
        self.originals: list[PDFPage] | None = None
        self._loading = False

    @property
    def closed(self) -> bool:
        return bool(getattr(self.stream, "closed", False))

    def fill_document(self, doc: LazyDocument) -> bool:
        with self.lock:
            if self._loading:
                return False
            if "_fill" not in doc.__dict__:
                return True
            closed = self.closed
            source = io.BytesIO(_native.document_bytes(self.native)) if closed else self.stream
            self._loading = True
            try:
                PDFDocument.__init__(doc, PDFParser(source), password=self.password)
                if closed:
                    # Before the close the original had read the page tree, but not much else.
                    self.originals = list(PDFPage.create_pages(doc))
                    doc._parser.fp = self.stream  # type: ignore[union-attr]
            finally:
                self._loading = False
            del doc.__dict__["_fill"]
            doc.__class__ = PDFDocument
            return True


class LazyPdf:
    """The lazy document of one `PDF` and its pages."""

    def __init__(self, native: _native.NativeDocument, stream: Any, password: str) -> None:
        self.native = native
        self._source = _Source(native, stream, password)
        self.document = LazyDocument(self._source.fill_document)
        self._pages: dict[int, weakref.ref[PDFPage]] = {}
        self._loaded: dict[int, tuple[Any, ...]] = {}

    @property
    def closed(self) -> bool:
        return self._source.closed

    def _is_page(self, index: int, page: PDFPage) -> bool:
        known = self._pages.get(index)
        return known is not None and known() is page

    def page(self, index: int) -> PDFPage:
        """`attrs` holds just what `Page.__init__` reads, until `release`."""
        page = LazyPage(lambda page: self._fill_page(index, page))
        page.__dict__["attrs"] = _native.page_boxes(self.native, index)
        self._pages[index] = weakref.ref(page)
        return page

    @staticmethod
    def release(page: PDFPage) -> None:
        state = page.__dict__
        if "_fill" in state:
            state.pop("attrs", None)

    @contextmanager
    def annotated(self, index: int, page: PDFPage) -> Iterator[None]:
        """Lets `Page.annots` read `page.annots` without filling the page."""
        state = page.__dict__
        with self._source.lock:
            if "_fill" not in state or not self._is_page(index, page) or self.closed:
                yield
                return
            state["annots"] = _native.page_annots(self.native, index)
            try:
                yield
            finally:
                if "_fill" in state:
                    del state["annots"]

    def unchanged(self, index: int, page: PDFPage) -> bool:
        """Whether the original interpreter would still see what the native engine parsed."""
        if not self._is_page(index, page):
            return False
        loaded = self._loaded.get(index)
        return loaded is None or loaded == self._interpreted(page)

    @staticmethod
    def _interpreted(page: PDFPage) -> tuple[Any, ...]:
        return (page.rotate, page.mediabox, id(page.resources), tuple(page.contents))

    def _fill_page(self, index: int, page: LazyPage) -> bool:
        source = self._source
        with source.lock:
            if "_fill" not in page.__dict__:
                return True
            if source.originals is None:
                source.originals = list(PDFPage.create_pages(self.document))
            page.__dict__.clear()
            page.__dict__.update(source.originals[index].__dict__)
            page.__class__ = PDFPage
            self._loaded[index] = self._interpreted(page)
            return True
