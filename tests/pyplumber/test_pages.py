import io
from concurrent.futures import ThreadPoolExecutor

import pdfplumber
import pytest
from pdfplumber.utils.exceptions import PdfminerException
from plumber_ops import canon
from plumber_samples import GRID, PROSE, RECT, pdf, text

import pdfminer_rs.pdfplumber as native

DATA = pdf(PROSE + RECT, GRID)


@pytest.fixture(autouse=True)
def fresh_stats():
    native.reset_stats()


def both(data=DATA, **kwargs):
    return [lib.open(io.BytesIO(data), **kwargs) for lib in (pdfplumber, native)]


def same(call, data=DATA, **kwargs):
    expected, got = (canon(call(document)) for document in both(data, **kwargs))
    assert got == expected
    return got


def fallbacks():
    return native.stats()["fallback"] + native.stats()["fallback_pages"]


def test_everything_runs_natively():
    same(lambda d: [p.extract_text() for p in d.pages])
    same(lambda d: [p.extract_text(layout=True) for p in d.pages])
    same(lambda d: [p.extract_words(extra_attrs=["fontname", "size"]) for p in d.pages])
    same(lambda d: d.pages[1].extract_tables())
    same(lambda d: d.pages[0].search(r"prose"))
    same(lambda d: d.pages[0].crop((0, 0, 200, 100)).extract_text())
    same(lambda d: [p.objects for p in d.pages])
    assert native.stats()["native"] > 0
    assert fallbacks() == 0


def test_classes():
    page = native.open(io.BytesIO(DATA)).pages[0]
    assert isinstance(page, pdfplumber.page.Page)
    assert isinstance(page.pdf, pdfplumber.PDF)
    assert isinstance(page.crop((0, 0, 50, 50)), pdfplumber.page.CroppedPage)
    assert isinstance(page.filter(bool), pdfplumber.page.FilteredPage)


def test_dicts_are_shared():
    page = native.open(io.BytesIO(DATA)).pages[0]
    assert page.chars is page.chars and page.objects["char"] is page.chars
    word = page.extract_words(return_chars=True)[0]
    assert word["chars"][0] is page.chars[0]
    assert page.search("Line", return_chars=True)[0]["chars"][0] is page.chars[0]
    assert page.within_bbox(page.bbox).chars[0] is page.chars[0]
    assert page.crop(page.bbox).chars[0] is not page.chars[0]


@pytest.mark.parametrize("derive", [lambda p: p, lambda p: p.within_bbox(p.bbox), lambda p: p.dedupe_chars()])
def test_changed_dicts_are_read_back(derive):
    def call(document):
        page = document.pages[0]
        derived = derive(page)
        before = derived.extract_text()
        page.chars[0]["text"] = "Q"
        del page.chars[5:9]
        return before, derived.extract_text(), derived.extract_words(), page.extract_text(x_tolerance=2)

    assert "Q" in str(same(call))


def test_edges_survive_later_changes():
    def call(document):
        page = document.pages[1]
        first = page.extract_table()
        page.lines.clear()
        cached = page.extract_table()
        page.flush_cache(["_edges"])
        return first, cached, page.extract_table()

    same(call)


@pytest.mark.parametrize("flushed", [["_edges"], ["_rect_edges"], ["_edges", "_curve_edges"], None])
@pytest.mark.parametrize("cached", [False, True])
def test_partly_flushed_edges(flushed, cached):
    def call(document):
        page = document.pages[0]
        page.find_tables()
        if cached:
            page.rect_edges[0]["top"] += 7
        page.flush_cache(flushed)
        if not cached:
            page.rects[0]["x0"] -= 9
        tables = [t.cells for t in page.find_tables()]
        return tables, page.rect_edges, page.curve_edges, page.edges

    assert same(call, pdf(GRID + RECT))[1]


class Upper:
    def process_object(self, obj):
        attr = super().process_object(obj)
        if "text" in attr:
            attr["text"] = attr["text"].upper()
        return attr


class FewChars:
    @property
    def chars(self):
        return super().chars[:4]


class NoRects:
    @property
    def objects(self):
        return {k: v for k, v in super().objects.items() if k != "rect"}


@pytest.mark.parametrize("mixin", [Upper, FewChars, NoRects])
def test_subclass_overrides(mixin):
    def call(document):
        lib = pdfplumber.page if type(document) is pdfplumber.PDF else native
        page = document.pages[0]
        cls = type(mixin.__name__, (mixin, lib.Page), {})
        page = cls(document, page.page_obj, 1)
        return page.extract_text(), page.extract_words(), page.crop((0, 0, 200, 200)).chars, page.rects

    same(call)


def test_override_on_a_native_page():
    """The page keeps its native index, so only the hook check can notice the override."""

    class Shouting(Upper, native.Page):
        pass

    document = native.open(io.BytesIO(DATA))
    page = document.pages[0]
    page.__class__ = Shouting
    assert page.extract_text().startswith("LINE 0 OF")
    assert native.stats()["native_pages"] == 0


def test_patched_original_is_used(monkeypatch):
    original = pdfplumber.page.Page.extract_words
    monkeypatch.setattr(pdfplumber.page.Page, "extract_words", lambda page, **kwargs: original(page, **kwargs)[:2])
    assert len(same(lambda d: d.pages[0].extract_words())) == 2


def test_private_layout():
    def call(document):
        page = document.pages[0]
        before = hasattr(page, "_layout")
        page.extract_text()
        assert page._layout is page.layout
        crop = page.crop((0, 0, 200, 100))
        crop.extract_text()
        page.close()
        return before, hasattr(crop, "_layout"), hasattr(page, "_layout")

    same(call)


def test_close_builds_no_layout(monkeypatch):
    built = []
    monkeypatch.setattr(native.Page, "layout", property(built.append))
    monkeypatch.setitem(native.Page._hooks, "layout", native.Page.layout)
    page = native.open(io.BytesIO(DATA)).pages[0]
    page.extract_text()
    page.close()
    assert fallbacks() == 0 and not built


def test_page_obj_changes_are_seen():
    def call(document):
        page = document.pages[0]
        page.page_obj.contents = document.pages[1].page_obj.contents
        return page.extract_text()

    assert "r0c0" in same(call)


def test_closed_page_and_document():
    def after_page_close(document):
        page = document.pages[0]
        text = page.extract_text()
        page.close()
        return text, page.extract_text()

    same(after_page_close)
    errors = []
    for lib in (pdfplumber, native):
        document = lib.open(io.BytesIO(DATA))
        page = document.pages[0]
        document.stream.close()
        with pytest.raises(PdfminerException) as caught:
            page.extract_text()
        errors.append(str(caught.value))
    assert errors[0] == errors[1]


@pytest.mark.parametrize(
    "kwargs",
    [
        {"pages": [2]},
        {"laparams": {}},
        {"laparams": {"all_texts": True, "boxes_flow": None}},
        {"unicode_norm": "NFKD"},
        {"laparams": {"line_margin": 0.1}, "unicode_norm": "NFC"},
    ],
)
def test_open_options(kwargs):
    data = pdf(PROSE + text("caf\xe9 \xbd \xaa", y=100), GRID)
    same(lambda d: [(p.page_number, p.initial_doctop, p.objects, p.extract_text()) for p in d.pages], data, **kwargs)


@pytest.mark.parametrize("rotate", [90, 180, 270, -90, 45, 450])
def test_rotated(rotate):
    same(lambda d: [(p.bbox, p.objects, p.extract_text(), p.extract_tables()) for p in d.pages],
         pdf(PROSE, GRID, page=b"/Rotate %d /CropBox [10 10 300 250]" % rotate))


@pytest.mark.parametrize("info", [b"<< /X 5 0 R >>", b"<< /X [5 0 R] >>", b"2 0 R", b"<< /X << /Y /Z >> >>"])
def test_metadata_that_reaches_a_page(info):
    """pdfplumber decodes such metadata in place, which changes the page itself."""
    same(lambda d: [p.extract_text() for p in d.pages], pdf(PROSE, info=info))


@pytest.mark.parametrize("data", [b"", b"nonsense", b"%PDF-1.4\n%%EOF", DATA[:200]])
def test_unreadable(data):
    errors = []
    for lib in (pdfplumber, native):
        with pytest.raises(Exception) as caught:
            len(lib.open(io.BytesIO(data)).pages[0].chars)
        errors.append((type(caught.value), str(caught.value)))
    assert errors[0] == errors[1]


def test_invalid_arguments():
    calls = [
        lambda p: p.extract_words(line_dir="ttb", char_dir="ttb"),
        lambda p: p.extract_words(nope=1),
        lambda p: p.extract_text_simple(nope=1),
        lambda p: p.crop((0, 0, 1000, 1000)),
        lambda p: p.crop((5, 5, 5, 5)),
        lambda p: p.find_tables({"vertical_strategy": "nope"}),
        lambda p: p.search("("),
    ]
    pages = [document.pages[0] for document in both()]
    for call in calls:
        errors = []
        for page in pages:
            with pytest.raises(Exception) as caught:
                call(page)
            errors.append((type(caught.value), str(caught.value)))
        assert errors[0] == errors[1]


def test_threads():
    data = pdf(*[PROSE + text(f"page {i}", y=100) for i in range(24)])
    expected = [p.extract_text() for p in pdfplumber.open(io.BytesIO(data)).pages]
    document = native.open(io.BytesIO(data))
    with ThreadPoolExecutor(8) as pool:
        assert list(pool.map(lambda p: p.extract_text(), document.pages)) == expected
    assert fallbacks() == 0
