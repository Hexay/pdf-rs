"""`pdfminer_rs.markitdown.convert` against `MarkItDown().convert`."""

import io
import os
import pathlib
import subprocess
import sys

import pytest
from markitdown import MarkItDown
from markitdown._pdf_limits import PdfLimits, pdf_context
from plumber_samples import GRID, PROSE, pdf

import pdfminer_rs.markitdown

HEAVY = ("markitdown", "pandas", "numpy", "onnxruntime", "magika", "requests")
FILES = {
    "prose": pdf(PROSE, PROSE),
    "form": pdf(GRID, GRID),
    "mixed": pdf(PROSE, GRID),
    "empty": pdf(b""),
    "broken": pdf(PROSE)[:300],
    "header only": b"%PDF-1.4\n",
    "late header": b"\n\n" + pdf(PROSE),
    "zip": b"PK\x03\x04junk",
    "text": b"just some text\n\n\n\nand more  \n",
    "nothing": b"",
}


def original(source):
    return MarkItDown().convert(source, file_extension=".pdf").markdown


def outcome(convert, source):
    try:
        return convert(source)
    except Exception as e:
        return type(e), str(e).replace("pdfminer_rs", "markitdown")


@pytest.mark.parametrize("name", FILES)
@pytest.mark.parametrize("kind", ["stream", "path"])
def test_same_result(name, kind, tmp_path):
    path = tmp_path / "file.pdf"
    path.write_bytes(FILES[name])
    sources = [path, path] if kind == "path" else [io.BytesIO(FILES[name]) for _ in range(2)]
    ours = outcome(pdfminer_rs.markitdown.convert, sources[0])
    assert ours == outcome(original, sources[1])
    if kind == "stream":
        assert sources[0].tell() == sources[1].tell()


def test_from_the_current_position():
    streams = [io.BytesIO(b"skipped" + FILES["prose"]) for _ in range(2)]
    for stream in streams:
        stream.seek(7)
    assert pdfminer_rs.markitdown.convert(streams[0]) == original(streams[1])
    assert streams[0].tell() == streams[1].tell()


@pytest.mark.parametrize("source", ["missing.pdf", pathlib.Path("missing.pdf"), "nul\0.pdf", 3, None])
def test_unusable_sources(source):
    assert outcome(pdfminer_rs.markitdown.convert, source) == outcome(original, source)


def test_surrounding_limits_hold():
    for convert in (pdfminer_rs.markitdown.convert, original):
        with pytest.raises(Exception, match="output character limit"), pdf_context(PdfLimits(max_output_chars=5)):
            convert(io.BytesIO(FILES["prose"]))


@pytest.mark.parametrize("name", ["prose", "form", "mixed", "empty"])
def test_loads_only_the_pdf_part(name, tmp_path):
    """Afterwards markitdown itself still imports and works."""
    path = tmp_path / "file.pdf"
    path.write_bytes(FILES[name])
    code = f"""
import sys
import pdfminer_rs.markitdown as ours
text = ours.convert({str(path)!r})
assert not [name for name in {HEAVY!r} if name in sys.modules]
from markitdown import MarkItDown
markitdown = MarkItDown()
assert markitdown.convert({str(path)!r}).markdown == text
ours.register(markitdown)
assert markitdown.convert({str(path)!r}).markdown == text == ours.convert({str(path)!r})
"""
    env = {**os.environ, "PYTHONPATH": str(pathlib.Path(pdfminer_rs.__file__).parents[1])}
    run = subprocess.run([sys.executable, "-c", code], env=env, capture_output=True, text=True)
    assert run.returncode == 0, run.stderr
