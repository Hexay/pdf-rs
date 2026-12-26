"""NativeDocument as the `doc` behind PDFObjRef and PDFStream."""

import gc
import io
import logging
import pickle
import weakref
from concurrent.futures import ThreadPoolExecutor

import pytest
from canon import canon, difference
from paths import UPSTREAM
from pdfminer import high_level
from pdfminer.layout import LTFigure, LTImage
from pdfminer.pdftypes import PDFObjectNotFound, PDFObjRef
from samples import FOUR_PAGES, RAISES_ON_THIRD

from pdfminer_rs import _native
from pdfminer_rs import pdfminer as ours

PASSWORDS = ("", "foo", "baz", "password")


@pytest.fixture
def document():
    try:
        return _native.NativeDocument(FOUR_PAGES, "", True)
    except _native.NativeUnsupported as e:
        pytest.skip(f"native core unavailable: {e}")


def test_getobj(document):
    catalog = document.getobj(1)
    assert document.getobj(1) is catalog
    assert canon(catalog["Pages"]) == ("ref", ["doc", "objid"], 2)
    assert catalog["Pages"].resolve() is document.getobj(2)
    with pytest.raises(PDFObjectNotFound):
        document.getobj(9999)
    assert PDFObjRef(document, 9999).resolve("default") == "default"


def test_other_attributes_come_from_the_original(document):
    assert document.catalog["Pages"].objid == 2
    with pytest.raises(AttributeError):
        _ = document.no_such_attribute


def test_pickle(document):
    copied = pickle.loads(pickle.dumps(PDFObjRef(document, 2)))
    assert canon(copied.resolve()) == canon(document.getobj(2))


def test_cycles_are_collected(document):
    class Probe:
        pass

    probe = Probe()
    alive = weakref.ref(probe)
    # A second document: the fixture keeps the first one alive.
    other = _native.NativeDocument(FOUR_PAGES, "", True)
    other.getobj(1).update(probe=probe, doc=other)
    del other, probe
    gc.collect()
    assert alive() is None


def test_bad_arguments(document):
    for options in ({"laparams": 5}, {"laparams": None}):
        with pytest.raises(_native.NativeUnsupported):
            _native.extract_page(document, 99, 1, **options)
    with pytest.raises(_native.NativeUnsupported):
        _native.NativeDocument(FOUR_PAGES, "\ud800", True)
    with pytest.raises(_native.NativeUnsupported):
        _native.NativeDocument(b"junk", "", True)


def test_a_raising_page(document):
    text = io.StringIO()
    with pytest.raises(KeyError, match="DescendantFonts"):
        ours.extract_text_to_fp(io.BytesIO(RAISES_ON_THIRD), text)
    assert text.getvalue() == "one\x0ctwo\x0c"


def test_threads(document):
    def work(_):
        data = io.BytesIO(FOUR_PAGES)
        shared = _native.extract_text(document, [0, 1, 2, 3], None, 0)
        return ours.extract_text(data), shared

    with ThreadPoolExecutor(8) as pool:
        assert len(set(pool.map(work, range(100)))) == 1


def images(item):
    for child in item:
        if isinstance(child, LTImage):
            yield child
        elif isinstance(child, LTFigure):
            yield from images(child)


def resolved(value):
    if isinstance(value, PDFObjRef):
        assert value.resolve() is value.resolve()
        return value.objid, canon(value.resolve())
    if isinstance(value, list):
        return [resolved(v) for v in value]
    return canon(value)


def describe(module, data, password):
    pages = module.extract_pages(io.BytesIO(data), password, maxpages=3)
    return [
        (canon(image), [(k, resolved(v)) for k, v in image.stream.attrs.items()])
        for page in pages
        for image in images(page)
    ]


def test_image_streams(document):
    logging.disable(logging.CRITICAL)
    seen = 0
    for path in UPSTREAM.rglob("*.pdf"):
        data = path.read_bytes()
        if len(data) > 300_000:
            continue
        for password in PASSWORDS:
            try:
                expected = describe(high_level, data, password)
            except Exception:
                continue
            assert difference(describe(ours, data, password), expected) is None, path
            seen += len(expected)
            break
    logging.disable(logging.NOTSET)
    if not seen:
        pytest.skip("no corpus")
