"""markitdown's PDF conversion on the native engine.

    text = pdfminer_rs.markitdown.convert("report.pdf")

or, inside a `MarkItDown` that handles other formats too:

    md = MarkItDown()
    pdfminer_rs.markitdown.register(md)

markitdown's own conversion code runs unchanged in both.
"""

from __future__ import annotations

TYPE_CHECKING = False
if TYPE_CHECKING:
    from pathlib import Path
    from typing import Any, BinaryIO

    from markitdown import MarkItDown

    from pdfminer_rs.markitdown._converter import PdfConverter

__all__ = ["PdfConverter", "convert", "register"]


def __getattr__(name: str) -> Any:
    if name != "PdfConverter":
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    from pdfminer_rs.markitdown._converter import PdfConverter

    return PdfConverter


def convert(source: str | Path | BinaryIO) -> str:
    """`MarkItDown().convert(source, file_extension=".pdf").markdown`, without the slow start.

    markitdown as a whole is imported only if this fails, to raise its own exceptions.
    """
    from pathlib import Path

    from pdfminer_rs.markitdown._direct import convert_stream

    if isinstance(source, (str, Path)):
        try:
            with open(source, "rb") as stream:
                text = convert_stream(stream)
        except (OSError, ValueError):  # A URL, for example.
            text = None
    else:
        text = convert_stream(source)
    if text is not None:
        return text

    from markitdown import MarkItDown

    markitdown = MarkItDown()
    register(markitdown)
    return markitdown.convert(source, file_extension=".pdf").markdown


def register(markitdown: MarkItDown) -> None:
    """Put the native converter in the place of markitdown's own, or add it if there is none."""
    from dataclasses import replace

    from markitdown.converters import PdfConverter as Original

    from pdfminer_rs.markitdown._converter import PdfConverter

    replaced = False
    registrations = markitdown._converters
    for i, registration in enumerate(registrations):
        if type(registration.converter) is Original:
            registrations[i] = replace(registration, converter=PdfConverter())
            replaced = True
    if not replaced:
        markitdown.register_converter(PdfConverter())
