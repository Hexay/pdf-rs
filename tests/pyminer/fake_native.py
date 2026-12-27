"""`_native` played by the original library, declining chosen pages: tests the Python layer alone."""

import io
from collections.abc import Iterable
from typing import Any

from pdfminer.converter import (
    HOCRConverter,
    HTMLConverter,
    PDFPageAggregator,
    TextConverter,
    XMLConverter,
)
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfinterp import PDFPageInterpreter, PDFResourceManager
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser

from pdfminer_rs.pdfminer._session import original_laparams


class NativeUnsupported(Exception):
    pass


class Recorder(io.StringIO):
    """Keeps every write."""

    def __init__(self) -> None:
        super().__init__()
        self.pieces: list[str] = []

    def write(self, text: str) -> int:
        self.pieces.append(text)
        return super().write(text)


class FakeNative:
    NativeUnsupported = NativeUnsupported

    def __init__(self, declined_pages: Iterable[int] = (), open_fails: bool = False) -> None:
        self.declined = set(declined_pages)
        self.open_fails = open_fails

    def NativeDocument(self, data: bytes, password: str, caching: bool) -> Any:  # noqa: N802
        if self.open_fails:
            raise NativeUnsupported("open")
        try:
            doc = PDFDocument(PDFParser(io.BytesIO(data)), password, caching)
            doc.native_pages = list(PDFPage.create_pages(doc))
        except Exception as e:
            raise NativeUnsupported(f"raises {type(e).__name__}") from e
        doc.page_count = len(doc.native_pages)
        return doc

    def check_laparams(self, laparams: Any) -> None:
        laparams = original_laparams(laparams)
        if laparams is not None and type(laparams).__name__ != "LAParams":
            raise NativeUnsupported("LAParams subclass")

    def _run(self, doc: Any, pageno: int, device: Any, rotation: int = 0) -> None:
        if pageno in self.declined:
            raise NativeUnsupported(f"page {pageno}")
        page = doc.native_pages[pageno]
        page.rotate = (page.rotate + rotation) % 360
        try:
            PDFPageInterpreter(device.rsrcmgr, device).process_page(page)
        except Exception as e:
            raise NativeUnsupported(f"raises {type(e).__name__}") from e

    def _text(self, doc: Any, pages: list[int], laparams: Any, rotation: int) -> Any:
        done: list[str] = []
        for i, pageno in enumerate(pages):
            out = Recorder()
            try:
                params = original_laparams(laparams)
                device = TextConverter(PDFResourceManager(), out, laparams=params)
                self._run(doc, pageno, device, rotation)
            except NativeUnsupported as e:
                return done, (i, str(e))
            done += out.pieces
        return done, None

    def extract_text(self, *args: Any) -> Any:
        pieces, failure = self._text(*args)
        return "".join(pieces), failure

    extract_text_pieces = _text

    def extract_markup(
        self,
        doc: Any,
        kind: str,
        pages: list[int],
        laparams: Any,
        rotation: int,
        codec: str | None,
        scale: Any,
        layoutmode: str,
        strip_control: bool,
        encoded: bool,
    ) -> Any:
        out = io.BytesIO() if codec else io.StringIO(newline="")
        common = {"codec": codec, "laparams": laparams}
        rsrcmgr = PDFResourceManager()
        try:
            if kind == "html":
                device: Any = HTMLConverter(
                    rsrcmgr, out, scale=scale, layoutmode=layoutmode, **common
                )
            else:
                cls = XMLConverter if kind == "xml" else HOCRConverter
                device = cls(rsrcmgr, out, stripcontrol=strip_control, **common)
            for pageno in pages:
                self._run(doc, pageno, device, rotation)
            device.close()
        except (UnicodeError, LookupError) as e:
            raise NativeUnsupported(type(e).__name__) from e
        value = out.getvalue()
        return value.decode(codec) if codec and not encoded else value

    def extract_page(self, doc: Any, pageno: int, pageid: int, laparams: Any) -> Any:
        device = PDFPageAggregator(PDFResourceManager(), pageno=pageid, laparams=laparams)
        self._run(doc, pageno, device)
        return device.get_result()

    def release_document(self, reference: Any) -> bool:
        return True
