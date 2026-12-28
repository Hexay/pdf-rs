"""markitdown's PDF conversion without importing pdfplumber and pdfminer.

markitdown's `_convert_pdf` runs on pages that have only what it uses. Every surprise raises, and
the caller then starts again with the real libraries.
"""

import builtins
import io
import sys
from collections.abc import Iterator
from contextlib import contextmanager
from functools import cache
from importlib.util import find_spec, module_from_spec
from types import FunctionType, ModuleType, SimpleNamespace
from typing import Any, BinaryIO

from pdfminer_rs import _native
from pdfminer_rs.markitdown._budget import charge, render

_LIBRARIES = ("pdfminer", "pdfplumber")
_BOXES = ("MediaBox", "CropBox", "TrimBox", "BleedBox", "ArtBox")

# The attributes of a `WordExtractor()`.
_WORD_DEFAULTS = {
    "x_tolerance": 3,
    "y_tolerance": 3,
    "x_tolerance_ratio": None,
    "y_tolerance_ratio": None,
    "keep_blank_chars": False,
    "use_text_flow": False,
    "vertical_ttb": True,
    "horizontal_ltr": True,
    "line_dir": "ttb",
    "char_dir": "ltr",
    "line_dir_rotated": "ltr",
    "char_dir_rotated": "ttb",
    "split_at_punctuation": "",
    "expansions": True,
}
_WORD_ARGUMENTS = {"keep_blank_chars", "x_tolerance", "y_tolerance"}


def usable() -> bool:
    """Not once the libraries are loaded: somebody may have changed them."""
    return sys.modules.keys().isdisjoint(_LIBRARIES) and all(map(find_spec, _LIBRARIES))


def _box(value: Any, rotation: int) -> tuple[Any, Any, Any, Any]:
    """pdfplumber's `_normalize_box`"""
    if type(value) is not list or len(value) != 4 or any(type(n) not in (int, float) for n in value):
        raise _native.NativeUnsupported("page box")
    x0, x1 = sorted((value[0], value[2]))
    y0, y1 = sorted((value[1], value[3]))
    return (y0, x0, y1, x1) if rotation in (90, 270) else (x0, y0, x1, y1)


class _Page:
    def __init__(self, session: "Session", index: int, doctop: Any) -> None:
        self._session = session
        self._index = index
        self._doctop = doctop
        attrs = _native.resolved_boxes(session.document, index)
        rotation = attrs.get("Rotate", 0)
        if type(rotation) is not int:
            raise _native.NativeUnsupported("page rotation")
        boxes = [_box(attrs[key], rotation % 360) for key in _BOXES if key in attrs or key == "MediaBox"]
        x0, y0, x1, y1 = boxes[0]
        height = y1 - y0
        self.bbox = (x0, height - y1, x1, height - y0)
        self._objects: _native.ObjectSet | None = None

    @property
    def width(self) -> Any:
        return self.bbox[2] - self.bbox[0]

    @property
    def height(self) -> Any:
        return self.bbox[3] - self.bbox[1]

    def _layout(self) -> _native.ObjectSet:
        if self._objects is None:
            geometry = (self.height, self.bbox[0], self.bbox[1], self._doctop)
            self._objects = self._session.layout(self._index, geometry)
        return self._objects

    def extract_words(self, **kwargs: Any) -> list[dict[str, Any]]:
        if not _WORD_ARGUMENTS.issuperset(kwargs):
            raise _native.NativeUnsupported("word arguments")
        options = _native.WordOpts(SimpleNamespace(**{**_WORD_DEFAULTS, **kwargs}))
        return _native.extract_words(self._layout().chars([]), options, [], None, False)

    def extract_text(self) -> str:
        """Only called for pages without a form, whose text the prose pass may need."""
        words = _native.WordOpts(SimpleNamespace(**_WORD_DEFAULTS))
        size = {"layout_width": self.width, "layout_height": self.height}
        options = _native.TextMapOpts({"layout_bbox": self.bbox, **size}, words)
        objects = self._layout()
        self._session.remember(self._index, objects)
        return _native.chars_to_textmap(objects.chars([]), words, options).as_string

    def close(self) -> None:
        self._session.page_closed(self._index)
        self._objects = None


class Session:
    """`open_pdf` and `extract_text` of converter_utils/_pdf.py for one conversion."""

    def __init__(self, limits: ModuleType) -> None:
        self.limits = limits
        self.document: _native.NativeDocument | None = None
        self._failed = False
        self._laparams = _native.DefaultLaparams()
        # Page index -> (char count, TextConverter output).
        self._texts: dict[int, tuple[int, str]] = {}
        self._prose = True

    @contextmanager
    def open_pdf(self, stream: io.BytesIO) -> Iterator[SimpleNamespace]:
        try:
            self.document = _native.NativeDocument(stream.read(), "")
            if not self.document.is_extractable or not _native.plain_info(self.document):
                raise _native.NativeUnsupported("permissions or metadata")
            pages: list[_Page] = []
            doctop = 0
            for index in range(self.document.page_count):
                pages.append(_Page(self, index, doctop))
                doctop += pages[-1].height
            yield SimpleNamespace(pages=pages)
        except BaseException:
            # markitdown answers with `extract_text`, which must then fail too.
            self._failed = True
            raise

    def layout(self, index: int, geometry: tuple[Any, Any, Any, Any]) -> _native.ObjectSet:
        return render(
            self.limits.pdf_budget(),
            lambda limit: _native.plumber_layout(
                self.document, index, index + 1, None, geometry, None, limit
            ),
        )

    def remember(self, index: int, objects: _native.ObjectSet) -> None:
        if self._prose:
            text = _native.converter_text(objects, self._laparams)
            self._texts[index] = (objects.char_count, text)

    def page_closed(self, index: int) -> None:
        """A form page means that the prose pass will not run."""
        if index not in self._texts:
            self._prose = False
            self._texts.clear()

    def extract_text(self, _: BinaryIO) -> str:
        if self._failed or self.document is None:
            raise _native.NativeUnsupported("failed before")
        with self.limits.PdfTextBuffer() as output:
            for index in range(self.document.page_count):
                known = self._texts.get(index)
                if known is None:
                    objects = self.layout(index, (0, 0, 0, 0))
                    text = _native.converter_text(objects, self._laparams)
                else:
                    charge(self.limits.pdf_budget(), known[0])
                    text = known[1]
                output.write(text)
            return output.getvalue()


@cache
def _converter(package: str) -> ModuleType:
    """markitdown's _pdf_converter.py as it is when pdfplumber is not installed."""

    def without_libraries(name: str, *args: Any, **kwargs: Any) -> Any:
        if name.partition(".")[0] in _LIBRARIES:
            raise ImportError(name)
        return builtins.__import__(name, *args, **kwargs)

    spec = find_spec(f"{package}.converters._pdf_converter")
    module = module_from_spec(spec)
    module.__dict__["__builtins__"] = {**vars(builtins), "__import__": without_libraries}
    spec.loader.exec_module(module)
    return module


def convert_pdf(package: str, limits: ModuleType, stream: BinaryIO, info: Any) -> str:
    module = _converter(package)
    converter = module.PdfConverter
    session = Session(limits)
    names = {
        **vars(module),
        "_dependency_exc_info": None,
        "open_pdf": session.open_pdf,
        "extract_text": session.extract_text,
    }
    original = converter._convert_pdf
    convert = FunctionType(original.__code__, names, original.__name__, original.__defaults__)
    text: str = convert(converter(), stream, info).markdown
    return text
