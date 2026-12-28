"""markitdown's conversion without pdfplumber and pdfminer, against the one with them."""

import io
import os
import pathlib
import subprocess
import sys

import pytest
from markitdown import StreamInfo, _pdf_limits
from pdfplumber.utils.text import WordExtractor
from plumber_samples import GRID, PROSE, pdf

import pdfminer_rs.markitdown
from pdfminer_rs import _native
from pdfminer_rs.markitdown import _direct, _light

FILES = {
    "prose": pdf(PROSE, PROSE),
    "form": pdf(GRID, GRID),
    "prose then form": pdf(PROSE, GRID),
    "form then prose": pdf(GRID, PROSE),
    "empty": pdf(b""),
    "null box": pdf(PROSE).replace(b"/MediaBox [", b"/CropBox null /MediaBox ["),
    "rotated": pdf(GRID, PROSE).replace(b"/MediaBox [", b"/Rotate 90 /MediaBox ["),
    "corners swapped": pdf(GRID).replace(b"[0 0 400 300]", b"[400 300.5 0 0]"),
}
INFO = StreamInfo(extension=".pdf")


def outcome(convert, data, **limits):
    """The text and the characters charged, or the error."""
    with _pdf_limits.pdf_context(_pdf_limits.PdfLimits(**limits)) as budget:
        try:
            return convert("markitdown", _pdf_limits, io.BytesIO(data), INFO), budget.characters
        except Exception as e:
            budget.failure = None
            return type(e), str(e)


@pytest.mark.parametrize("name", FILES)
def test_same_text_and_charge(name):
    result = outcome(_light.convert_pdf, FILES[name])
    assert isinstance(result[0], str)
    assert result == outcome(_direct._convert_with_libraries, FILES[name])


@pytest.mark.parametrize("name", ["prose", "form", "prose then form"])
@pytest.mark.parametrize("limit", ["max_chars_per_page", "max_total_chars", "max_output_chars"])
@pytest.mark.parametrize("value", [1, 20, 60, 100, 200, 400])
def test_same_limits(name, limit, value):
    ours = outcome(_light.convert_pdf, FILES[name], **{limit: value})
    theirs = outcome(_direct._convert_with_libraries, FILES[name], **{limit: value})
    assert ours == theirs


def test_word_defaults():
    extractor = WordExtractor()
    for name, value in _light._WORD_DEFAULTS.items():
        actual = getattr(extractor, name)
        assert (bool(actual) if name == "expansions" else actual) == value


@pytest.mark.parametrize(
    "old, new",
    [
        (b"/MediaBox [", b"/Rotate 90.5 /MediaBox ["),
        (b"/MediaBox [", b"/CropBox [0 0 /A 9] /MediaBox ["),
    ],
)
def test_odd_pages_are_declined(old, new):
    data = FILES["prose"]
    assert old in data
    kind, _ = outcome(_light.convert_pdf, data.replace(old, new))
    assert kind is _native.NativeUnsupported


def run(code):
    env = {**os.environ, "PYTHONPATH": str(pathlib.Path(pdfminer_rs.__file__).parents[1])}
    done = subprocess.run([sys.executable, "-c", code], env=env, capture_output=True, text=True)
    assert done.returncode == 0, done.stderr


@pytest.mark.parametrize("name", FILES)
def test_libraries_stay_unloaded(name, tmp_path):
    path = tmp_path / "file.pdf"
    path.write_bytes(FILES[name])
    run(f"""
import sys
from pdfminer_rs.markitdown import convert
text = convert({str(path)!r})
assert not {{"pdfminer", "pdfplumber", "markitdown"}} & set(sys.modules)
import pdfplumber
assert convert({str(path)!r}) == text
""")


def test_a_change_to_pdfplumber_counts(tmp_path):
    path = tmp_path / "file.pdf"
    path.write_bytes(FILES["form"])
    run(f"""
import pdfplumber.page
from pdfminer_rs.markitdown import _light, convert
assert not _light.usable()
""")
