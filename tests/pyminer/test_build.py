"""Side effects of building pages natively: collector state, shared values, document lifetime."""

import copy
import gc
import io
import pickle
import threading
import weakref
from concurrent.futures import ThreadPoolExecutor

import pytest
from canon import canon, difference
from pdfminer import high_level
from pdfminer.layout import LTChar, LTContainer, LTFigure, LTImage
from pdfminer.psparser import PSLiteralTable
from samples import FOUR_PAGES, IMAGE_PAGE, RAISES_ON_THIRD, pdf

from pdfminer_rs import pdfminer as ours

BIG_PAGES = pdf([b"some text " * 300] * 4)


@pytest.fixture(autouse=True)
def collector():
    ours.reset_stats()
    yield
    gc.enable()


def native_pages() -> int:
    return ours.stats()["native_pages"]


def pages(data, module=ours, **options):
    return module.extract_pages(io.BytesIO(data), **options)


def walk(item):
    yield item
    if isinstance(item, LTContainer):
        for child in item:
            yield from walk(child)


def image(page):
    return next(o for o in walk(page) if isinstance(o, LTImage))


@pytest.fixture(params=[True, False], ids=["enabled", "disabled"])
def enabled(request, collector):
    if not request.param:
        gc.disable()
    return request.param


def test_collector_state_is_kept(enabled):
    for _ in pages(BIG_PAGES):
        assert gc.isenabled() is enabled
    assert gc.isenabled() is enabled
    assert native_pages() == 4


def test_collector_state_after_early_close(enabled):
    generator = pages(BIG_PAGES)
    next(generator)
    generator.close()
    assert gc.isenabled() is enabled


def test_collector_state_after_a_raising_page(enabled):
    generator = pages(RAISES_ON_THIRD)
    next(generator), next(generator)
    with pytest.raises(KeyError, match="DescendantFonts"):
        next(generator)
    assert gc.isenabled() is enabled


def on_literal(monkeypatch, action):
    """Run `action` in the Python code that turns names into literals."""

    class Table(dict):
        def __contains__(self, name):
            action()
            return super().__contains__(name)

    monkeypatch.setattr(PSLiteralTable, "dict", Table(PSLiteralTable.dict))


def test_python_code_never_sees_the_pause(enabled, monkeypatch):
    seen = []
    on_literal(monkeypatch, lambda: seen.append(gc.isenabled()))
    list(pages(IMAGE_PAGE))
    assert native_pages() == 1
    assert set(seen) == {enabled}


def test_collector_state_after_an_error_while_building(enabled, monkeypatch):
    on_literal(monkeypatch, lambda: 1 // 0)
    with pytest.raises(ZeroDivisionError):
        list(pages(IMAGE_PAGE))
    assert gc.isenabled() is enabled


def test_threads_never_see_the_pause():
    done = threading.Event()
    seen = set()

    def watch():
        while not done.is_set():
            seen.add(gc.isenabled())

    watcher = threading.Thread(target=watch)
    watcher.start()
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(lambda _: canon(list(pages(BIG_PAGES))), range(12)))
    done.set()
    watcher.join()
    assert seen == {True}
    assert gc.isenabled()
    assert all(result == results[0] for result in results)


def test_disabling_from_another_thread_lasts():
    started = threading.Event()

    def work():
        for _ in range(5):
            for _ in pages(BIG_PAGES):
                started.set()

    worker = threading.Thread(target=work)
    worker.start()
    started.wait()
    gc.disable()
    worker.join()
    assert not gc.isenabled()


@pytest.mark.parametrize("data", [FOUR_PAGES, BIG_PAGES, IMAGE_PAGE])
@pytest.mark.parametrize("clone", [copy.copy, copy.deepcopy, lambda o: pickle.loads(pickle.dumps(o))])
def test_copies(data, clone):
    for page, expected in zip(pages(data), pages(data, high_level), strict=True):
        assert difference(canon(clone(page)), canon(clone(expected))) is None


def test_attributes_are_independent():
    page = next(pages(BIG_PAGES))
    first, second = [o for o in walk(page) if isinstance(o, LTChar)][:2]
    before = canon(second)
    first.x0 += 1
    first.extra = first
    del first.matrix
    assert canon(second) == before
    assert list(vars(first))[-1] == "extra"


@pytest.mark.parametrize("text", [b"", b"a", b"aa\\000a", b"\\000\\000", b"\\200\\377 \\225"])
def test_texts(text):
    data = pdf([text])
    assert canon(list(pages(data))) == canon(list(pages(data, high_level)))


def document(page):
    return weakref.ref(image(page).stream.attrs["ColorSpace"].doc)


def test_document_is_freed_without_the_collector():
    gc.disable()
    (page,) = pages(IMAGE_PAGE)
    first = document(page)
    assert first() is not None
    del page
    (page,) = pages(IMAGE_PAGE)
    assert first() is None
    second = document(page)
    del page
    list(pages(FOUR_PAGES))
    assert second() is None


@pytest.mark.parametrize("keep", ["page", "image", "stream", "attrs", "ref", "document"])
def test_document_in_use_keeps_its_cache(keep):
    (page,) = pages(IMAGE_PAGE)
    ref = image(page).stream.attrs["ColorSpace"]
    ref.resolve().append("changed")
    kept = {
        "page": page,
        "image": image(page),
        "stream": image(page).stream,
        "attrs": image(page).stream.attrs,
        "ref": ref,
        "document": ref.doc,
    }[keep]
    del page, ref
    for _ in range(3):
        list(pages(FOUR_PAGES))
    doc = {
        "page": lambda: image(kept).stream.attrs["ColorSpace"].doc,
        "image": lambda: kept.stream.attrs["ColorSpace"].doc,
        "stream": lambda: kept.attrs["ColorSpace"].doc,
        "attrs": lambda: kept["ColorSpace"].doc,
        "ref": lambda: kept.doc,
        "document": lambda: kept,
    }[keep]()
    assert doc.getobj(6)[-1] == "changed"


def test_figures_are_covered():
    page = next(pages(IMAGE_PAGE))
    assert any(isinstance(o, LTFigure) for o in walk(page))
    assert native_pages() == 1
