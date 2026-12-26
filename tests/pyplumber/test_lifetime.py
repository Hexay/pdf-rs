"""Pages after a close, annotations and edges that are made without pdfminer's objects."""

import gc
import io
import weakref

import pdfplumber
import pytest
from pdfplumber import utils
from plumber_samples import GRID, PROSE, RECT, pdf
from test_pages import DATA, both, fallbacks, same

import pdfminer_rs.pdfplumber as native

LINK = (
    b"/Annots [<< /Type /Annot /Subtype /Link /Rect [20 20 90 40] /Contents (note) /T (title) "
    b"/A << /S /URI /URI (http://example.com/) >> >> << /Subtype /Text /Rect [5 6 7 8] >>]"
)
ANNOTATED = pdf(PROSE + RECT, GRID, page=LINK)
CURVE = b"100 100 m 120 140 160 140 180 100 c 190 90 l h S\n"


@pytest.fixture(autouse=True)
def fresh_stats():
    native.reset_stats()


@pytest.fixture
def no_collector():
    gc.collect()
    gc.disable()
    yield
    gc.enable()


@pytest.mark.parametrize("read", [lambda p: p.extract_text(), lambda p: p.chars, lambda p: p.edges])
def test_closed_documents_need_no_collector(no_collector, read):
    with native.open(io.BytesIO(DATA)) as document:
        refs = [weakref.ref(document)]
        for page in document.pages:
            read(page)
            page.close()
            refs.append(weakref.ref(page))
    del document, page
    assert [ref() for ref in refs] == [None] * 3


def test_page_members_after_close():
    def call(document):
        page = document.pages[0]
        crop = page.crop((0, 0, 200, 100))
        page.close()
        assert page.root_page is page and crop.root_page is page
        assert page.get_textmap is page.get_textmap
        return page.get_textmap().as_string, crop.extract_text(), page.extract_text()

    same(call)


def test_text_read_before_close_stays_cached():
    def call(document):
        page = document.pages[0]
        page.extract_text()
        document.close()
        return page.extract_text(), page.get_textmap.cache_info().hits

    same(call)


def test_pages_after_document_close():
    def call(document):
        before = document.pages
        document.close()
        after = document.pages
        assert after is document.pages and after[0] is not before[0]
        return [(p.page_number, p.bbox, p.initial_doctop) for p in after], hasattr(document, "_pages")

    same(call)


def test_document_close_honours_a_patched_page(monkeypatch):
    closed = []
    monkeypatch.setattr(native.Page, "close", lambda page: closed.append(page.page_number))
    document = native.open(io.BytesIO(DATA))
    document.pages  # noqa: B018
    document.close()
    assert closed == [1, 2]


def annots(page):
    return [{k: v for k, v in a.items() if k != "data"} for a in page.annots], page.hyperlinks


@pytest.mark.parametrize("page", [LINK, LINK + b" /Rotate 90", LINK + b" /CropBox [10 10 300 250]"])
def test_annots(page):
    data = pdf(PROSE, GRID, page=page)
    assert same(lambda d: [annots(p) for p in d.pages], data)
    same(lambda d: [annots(p.crop((0, 0, 100, 290), strict=False)) for p in d.pages], data)
    same(lambda d: [list(a["data"]) for p in d.pages for a in p.annots], data)
    assert fallbacks() == 0


def test_annots_of_a_changed_page():
    def replaced(document):
        page = document.pages[0]
        first = annots(page)
        page.page_obj.annots = page.page_obj.annots[:1]
        return first, annots(page), page.page_obj.annots is page.page_obj.annots

    def swapped(document):
        page, other = document.pages
        other.page_obj.annots = []
        page.page_obj = other.page_obj
        return annots(page)

    same(replaced, ANNOTATED)
    same(swapped, ANNOTATED)


def edges(page):
    return page.rect_edges, page.curve_edges, page.edges, page.horizontal_edges, page.vertical_edges


def test_edges():
    data = pdf(PROSE + RECT + CURVE, GRID)
    same(lambda d: [edges(p) for p in d.pages], data)
    same(lambda d: [edges(p.crop((10, 10, 250, 200))) for p in d.pages], data)
    assert fallbacks() == 0
    page = native.open(io.BytesIO(data)).pages[0]
    assert page.edges is page.edges and page.rect_edges is page.rect_edges


def test_edges_of_changed_objects():
    def call(document):
        page = document.pages[0]
        page.rects[0]["x1"] = 99
        page.rects[0]["extra"] = "kept"
        return edges(page)

    same(call, pdf(RECT + CURVE))


def test_patched_edge_function(monkeypatch):
    def patched(rect):
        return [{**utils.line_to_edge(rect), "patched": True}]

    for module in (utils, utils.geometry):
        monkeypatch.setattr(module, "rect_to_edges", patched)
    got = [document.pages[0].rect_edges for document in both(pdf(RECT))]
    assert got[0] == got[1] and got[1][0]["patched"]


def test_mutated_line_chars():
    def call(document):
        page = document.pages[0]
        first = page.extract_text_lines()
        first[0]["chars"][0]["x0"] = 1.5
        return first, page.extract_text_lines(), page.search("Line")

    same(call)


def test_line_chars_are_the_pages_own():
    page = native.open(io.BytesIO(DATA)).pages[0]
    assert page.extract_text_lines()[0]["chars"][0] is page.chars[0]
    assert pdfplumber.open(io.BytesIO(DATA)).pages[0].extract_text_lines() == page.extract_text_lines()
