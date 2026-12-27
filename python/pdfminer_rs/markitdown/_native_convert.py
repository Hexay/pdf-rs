"""Runs markitdown's PDF conversion with `open_pdf` and `extract_text` replaced."""

from types import FunctionType, ModuleType
from typing import Any

from pdfminer_rs.markitdown._session import Session


def native_convert(original: Any, helpers: ModuleType, limits: ModuleType) -> FunctionType:
    """The function `original` (`PdfConverter._convert_pdf`) for one conversion."""
    session = Session(helpers, limits)
    names = dict(original.__globals__)
    # Someone else's replacement of these stays in force.
    for name in ("open_pdf", "extract_text"):
        if names[name] is getattr(helpers, name):
            names[name] = getattr(session, name)
    return FunctionType(
        original.__code__, names, original.__name__, original.__defaults__, original.__closure__
    )
