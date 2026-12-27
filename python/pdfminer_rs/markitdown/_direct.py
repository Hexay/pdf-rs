"""PDF to Markdown with markitdown's PDF code alone.

`import markitdown` loads the converters of every format, pandas and onnxruntime included, which
takes longer than most PDFs. Its PDF modules need none of that, so they are loaded from the
installed package under another name, leaving `markitdown` itself untouched.
"""

import io
import re
import sys
from importlib import import_module
from importlib.machinery import ModuleSpec
from importlib.util import find_spec, module_from_spec
from typing import Any, BinaryIO

_ALIAS = "pdfminer_rs.markitdown._pdf_only"


def _package() -> str:
    """The name to import markitdown's modules from."""
    if "markitdown" in sys.modules:
        return "markitdown"
    if _ALIAS not in sys.modules:
        found = find_spec("markitdown")
        if found is None or not found.submodule_search_locations:
            raise ModuleNotFoundError("No module named 'markitdown'", name="markitdown")
        root = found.submodule_search_locations[0]
        # Packages without their __init__.py, which is what imports everything.
        for name, path in ((f"{_ALIAS}.converters", f"{root}/converters"), (_ALIAS, root)):
            spec = ModuleSpec(name, None, is_package=True)
            spec.submodule_search_locations = [path]
            sys.modules[name] = module_from_spec(spec)
    return _ALIAS


def _convert_pdf(stream: BinaryIO) -> str:
    from pdfminer_rs.markitdown._native_convert import native_convert

    package = _package()
    limits = import_module(f"{package}._pdf_limits")
    helpers = import_module(f"{package}.converter_utils._pdf")
    converter = import_module(f"{package}.converters._pdf_converter").PdfConverter
    info = import_module(f"{package}._stream_info").StreamInfo(extension=".pdf")
    with limits.pdf_context():
        convert = native_convert(converter._convert_pdf, helpers, limits)
        text: str = convert(converter(), stream, info).markdown
    # As at the end of MarkItDown._convert_with_context.
    text = "\n".join(line.rstrip() for line in re.split(r"\r?\n", text))
    return re.sub(r"\n{3,}", "\n\n", text)


def convert_stream(stream: Any) -> str | None:
    """None if this is a case for the whole of markitdown; the position is then unchanged."""
    if not isinstance(stream, io.IOBase) or not stream.seekable():
        return None
    start = stream.tell()
    try:
        # Without this another converter might accept it, or the conversion might fail.
        if stream.read(5) != b"%PDF-":
            return None
        stream.seek(start)
        return _convert_pdf(stream)
    except Exception:
        return None
    finally:
        stream.seek(start)
