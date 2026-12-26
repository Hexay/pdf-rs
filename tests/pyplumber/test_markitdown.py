import io

import pytest
from markitdown import MarkItDown, StreamInfo
from markitdown._pdf_limits import PdfLimits, pdf_context
from markitdown.converters import PdfConverter as Original
from plumber_samples import GRID, PROSE, pdf

import pdfminer_rs.markitdown
import pdfminer_rs.pdfplumber
from pdfminer_rs import _native
from pdfminer_rs.markitdown import PdfConverter

INFO = StreamInfo(extension=".pdf")
FILES = {
    "prose": pdf(PROSE, PROSE),
    "form": pdf(GRID, GRID),
    "mixed": pdf(PROSE, GRID),
    "empty": pdf(b""),
    "broken": pdf(PROSE)[:300],
}


def outcome(converter, data, **limits):
    try:
        with pdf_context(PdfLimits(**limits)) as budget:
            return converter.convert(io.BytesIO(data), INFO).markdown, budget.characters
    except Exception as e:
        return type(e), str(e)


@pytest.mark.parametrize("name", FILES)
def test_same_markdown_and_charge(name):
    assert outcome(PdfConverter(), FILES[name]) == outcome(Original(), FILES[name])


@pytest.mark.parametrize("name", ["prose", "form", "mixed"])
@pytest.mark.parametrize("limit", ["max_chars_per_page", "max_total_chars", "max_output_chars", "max_input_bytes"])
def test_limits_fail_at_the_same_value(name, limit):
    """The original's smallest passing value passes and the one below fails, with its message."""
    data = FILES[name]
    low, high = 1, 100_000
    while low < high:
        middle = (low + high) // 2
        if isinstance(outcome(Original(), data, **{limit: middle})[0], str):
            high = middle
        else:
            low = middle + 1
    for value in (1, low - 1, low, low + 1):
        expected = outcome(Original(), data, **{limit: value})
        assert outcome(PdfConverter(), data, **{limit: value}) == expected
        assert isinstance(expected[0], str) == (value >= low)


def test_prose_is_laid_out_once(monkeypatch):
    calls = []
    layout = _native.plumber_layout
    monkeypatch.setattr(_native, "plumber_layout", lambda *a: calls.append(a[1]) or layout(*a))
    opened = []
    document = _native.NativeDocument
    monkeypatch.setattr(_native, "NativeDocument", lambda *a: opened.append(1) or document(*a))
    PdfConverter().convert(io.BytesIO(FILES["prose"]), INFO)
    assert calls == [0, 1]
    assert opened == [1]


def test_replaced_helpers_stay_in_force(monkeypatch):
    monkeypatch.setattr(
        "markitdown.converters._pdf_converter.extract_text", lambda stream: "from the patch"
    )
    assert PdfConverter().convert(io.BytesIO(FILES["prose"]), INFO).markdown == "from the patch"


def test_register():
    ours, theirs = MarkItDown(), MarkItDown()
    before = [(type(r.converter), r.priority) for r in ours._converters]
    pdfminer_rs.markitdown.register(ours)
    after = [(type(r.converter), r.priority) for r in ours._converters]
    assert after == [(PdfConverter if c is Original else c, p) for c, p in before]
    pdfminer_rs.pdfplumber.reset_stats()
    for data in FILES.values():
        results = []
        for markitdown in (theirs, ours):
            try:
                results.append(markitdown.convert_stream(io.BytesIO(data), file_extension=".pdf").markdown)
            except Exception as e:
                results.append((type(e), str(e)))
        assert results[0] == results[1]
    assert pdfminer_rs.pdfplumber.stats()["native_pages"] > 0


def test_register_without_a_builtin_converter():
    markitdown = MarkItDown(enable_builtins=False)
    pdfminer_rs.markitdown.register(markitdown)
    assert [type(r.converter) for r in markitdown._converters] == [PdfConverter]
