"""One call's native document, with the original library standing in page by page.

The original is imported only when it is needed: that takes longer than reading a small file.
"""

from __future__ import annotations

import io
import weakref
from collections import deque

from pdfminer_rs import _native
from pdfminer_rs.pdfminer._stats import STATS

TYPE_CHECKING = False
if TYPE_CHECKING:
    from collections.abc import Container, Iterator
    from typing import Any

    from pdfminer.layout import LTPage
    from pdfminer.pdfinterp import PDFResourceManager
    from pdfminer.pdfpage import PDFPage

DEFAULT_LAPARAMS = _native.DefaultLaparams()


def original_laparams(laparams: Any) -> Any:
    if laparams is not DEFAULT_LAPARAMS:
        return laparams
    from pdfminer.layout import LAParams

    return LAParams()


class Declined(Exception):
    """The native engine does not take this call; the message is the reason."""


def check_arguments(
    page_numbers: Any, maxpages: Any, password: Any, caching: Any, laparams: Any
) -> None:
    kind = type(page_numbers)
    if kind in (list, tuple, set, frozenset):
        if any(type(n) is not int for n in page_numbers):
            raise Declined("page_numbers items")
    elif page_numbers is not None and kind is not range:
        raise Declined("page_numbers container")
    if type(maxpages) is not int:
        raise Declined("maxpages type")
    if type(password) is not str:
        raise Declined("password type")
    if type(caching) is not bool:
        raise Declined("caching type")
    try:
        _native.check_laparams(laparams)
    except _native.NativeUnsupported as e:
        raise Declined(str(e)) from e


def selected(count: int, pagenos: Container[int] | None, maxpages: int) -> Iterator[int]:
    """The page loop of `PDFPage.get_pages`; skipped pages do not check `maxpages`."""
    for pageno in range(count):
        if pagenos and (pageno not in pagenos):
            continue
        yield pageno
        if maxpages and maxpages <= pageno + 1:
            break


class Session:
    def __init__(self, fp: Any, password: str, caching: bool) -> None:
        self.fp = fp
        self.password = password
        self.caching = caching
        self.declined = False
        self._pages: Iterator[tuple[int, PDFPage]] | None = None
        self._rsrcmgr: PDFResourceManager | None = None
        try:
            self._start = fp.tell()
        except Exception as e:
            raise Declined("unseekable input") from e
        try:
            self.doc = self._open()
        except BaseException:
            self.rewind()
            raise

    def _open(self) -> Any:
        try:
            self.fp.seek(0)
            data = self.fp.read()
        except Exception as e:
            raise Declined("unreadable input") from e
        if type(data) is not bytes:
            raise Declined("input is not bytes")
        try:
            return _native.NativeDocument(data, self.password, self.caching)
        except _native.NativeUnsupported as e:
            raise Declined(str(e)) from e

    def rewind(self) -> None:
        """Back to the caller's position, for a rerun by the original."""
        try:
            self.fp.seek(self._start)
        except Exception:  # noqa: S110 - the original will meet and report the same error
            pass

    def announce(self) -> None:
        """The one log message of `PDFPage.get_pages`. Call once, when no full rerun can follow."""
        if not self.doc.is_extractable:
            import logging

            logging.getLogger("pdfminer.pdfpage").warning(
                f"The PDF {self.fp!r} contains a metadata field "
                "indicating that it should not allow "
                "text extraction. Ignoring this field "
                "and proceeding. Use the check_extractable "
                "if you want to raise an error in this case"
            )

    def check_open(self) -> None:
        """Raise the original's error if the caller closed the file between two pages."""
        self.fp.seek(0, io.SEEK_END)

    def _decline_page(self, reason: str) -> None:
        self.declined = True
        STATS.decline(reason)
        STATS.add(fallback_pages=1)

    def _run_original(self, pageno: int, device: Any, rotation: int = 0) -> None:
        from pdfminer.pdfdocument import PDFDocument
        from pdfminer.pdfinterp import PDFPageInterpreter
        from pdfminer.pdfpage import PDFPage
        from pdfminer.pdfparser import PDFParser

        if self._pages is None:
            doc = PDFDocument(PDFParser(self.fp), password=self.password, caching=self.caching)
            self._pages = enumerate(PDFPage.create_pages(doc))
        for i, page in self._pages:
            if i == pageno:
                page.rotate = (page.rotate + rotation) % 360
                PDFPageInterpreter(device.rsrcmgr, device).process_page(page)
                return
        raise RuntimeError(f"page {pageno} exists only in the native engine")

    @property
    def rsrcmgr(self) -> PDFResourceManager:
        if self._rsrcmgr is None:
            from pdfminer.pdfinterp import PDFResourceManager

            self._rsrcmgr = PDFResourceManager(caching=self.caching)
        return self._rsrcmgr

    def text(self, pagenos: list[int], laparams: Any, rotation: int = 0) -> str:
        out: list[str] = []
        while pagenos:
            text, failure = _native.extract_text(self.doc, pagenos, laparams, rotation)
            out.append(text)
            done = len(pagenos) if failure is None else failure[0]
            STATS.add(native_pages=done)
            if failure is not None:
                self._decline_page(failure[1])
                from pdfminer.converter import TextConverter

                with io.StringIO() as page_out:
                    params = original_laparams(laparams)
                    device = TextConverter(self.rsrcmgr, page_out, laparams=params)
                    self._run_original(pagenos[done], device, rotation)
                    out.append(page_out.getvalue())
            pagenos = pagenos[done + 1 :]
        return "".join(out)

    def text_pieces(self, pagenos: list[int], laparams: Any, rotation: int) -> list[str]:
        """One string per `write` call of the original."""
        pieces, failure = _native.extract_text_pieces(self.doc, pagenos, laparams, rotation)
        if failure is not None:
            raise Declined(failure[1])
        STATS.add(native_pages=len(pagenos))
        return pieces

    def markup(self, kind: str, pagenos: list[int], *options: Any) -> Any:
        try:
            text = _native.extract_markup(self.doc, kind, pagenos, *options)
        except (_native.NativeUnsupported, UnicodeEncodeError) as e:
            raise Declined(str(e)) from e
        STATS.add(native_pages=len(pagenos))
        return text

    def layout(self, pageno: int, pageid: int, laparams: Any) -> LTPage:
        try:
            page = _native.extract_page(self.doc, pageno, pageid, laparams)
        except _native.NativeUnsupported as e:
            reason = str(e)
        else:
            STATS.add(native_pages=1)
            return page
        self._decline_page(reason)
        from pdfminer.converter import PDFPageAggregator

        device = PDFPageAggregator(self.rsrcmgr, pageno=pageid, laparams=laparams)
        self._run_original(pageno, device)
        return device.get_result()


# Documents whose last page the caller may still hold; the oldest are left to the collector.
_FINISHED: deque[Any] = deque(maxlen=8)


def release_finished(session: Session | None = None) -> None:
    """Free the documents of finished `extract_pages` calls that nobody uses any more."""
    if session is not None:
        _FINISHED.append(weakref.ref(session.doc))
        del session.doc
    for ref in list(_FINISHED):
        if _native.release_document(ref) and ref in _FINISHED:
            _FINISHED.remove(ref)


def finish(session: Session | None) -> None:
    """Count one call: native only if every page was."""
    if session is None or session.declined:
        STATS.add(fallback=1)
    else:
        STATS.add(native=1)
