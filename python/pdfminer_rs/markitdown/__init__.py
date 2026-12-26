"""markitdown's PDF converter on the native engine.

    md = MarkItDown()
    pdfminer_rs.markitdown.register(md)

markitdown's own conversion code runs unchanged; only its `open_pdf` and `extract_text` are
replaced, by versions that share one parse of the file.
"""

from dataclasses import replace
from types import FunctionType
from typing import Any, BinaryIO

from markitdown import DocumentConverterResult, MarkItDown, StreamInfo
from markitdown.converter_utils import _pdf
from markitdown.converters import PdfConverter as _PdfConverter

from pdfminer_rs.markitdown._session import Session

__all__ = ["PdfConverter", "register"]


class PdfConverter(_PdfConverter):
    def _convert_pdf(
        self, file_stream: BinaryIO, stream_info: StreamInfo, **kwargs: Any
    ) -> DocumentConverterResult:
        session = Session()
        original = _PdfConverter._convert_pdf
        names = dict(original.__globals__)
        # Someone else's replacement of these stays in force.
        for name in ("open_pdf", "extract_text"):
            if names[name] is getattr(_pdf, name):
                names[name] = getattr(session, name)
        convert = FunctionType(
            original.__code__,
            names,
            original.__name__,
            original.__defaults__,
            original.__closure__,
        )
        return convert(self, file_stream, stream_info, **kwargs)


def register(markitdown: MarkItDown) -> None:
    """Put the native converter in the place of markitdown's own, or add it if there is none."""
    replaced = False
    registrations = markitdown._converters
    for i, registration in enumerate(registrations):
        if type(registration.converter) is _PdfConverter:
            registrations[i] = replace(registration, converter=PdfConverter())
            replaced = True
    if not replaced:
        markitdown.register_converter(PdfConverter())
