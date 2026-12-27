"""The Python layer against pdfminer.high_level, with `_native` faked: every way of falling back
must be invisible."""

import codecs
import inspect
import io
import itertools
import os
import pathlib
import subprocess
import sys

import pytest
from canon import canon, difference
from fake_native import FakeNative
from pdfminer import high_level
from pdfminer.layout import LAParams
from samples import FOUR_PAGES, RAISES_ON_THIRD

from pdfminer_rs import pdfminer as ours
from pdfminer_rs.pdfminer import _session

FAKES = {
    "native": lambda: FakeNative(),
    "first": lambda: FakeNative([0]),
    "middle": lambda: FakeNative([1, 2]),
    "last": lambda: FakeNative([3]),
    "all": lambda: FakeNative(range(4)),
    "open": lambda: FakeNative(open_fails=True),
}
DOCUMENTS = {"four": FOUR_PAGES, "raises": RAISES_ON_THIRD, "junk": b"not a pdf", "empty": b""}


@pytest.fixture(params=FAKES)
def fake(request, monkeypatch):
    native = FAKES[request.param]()
    monkeypatch.setattr(_session, "_native", native)
    ours.reset_stats()
    return request.param


def outcome(function, *args, **kwargs):
    try:
        return "returned", function(*args, **kwargs)
    except Exception as e:
        return "raised", type(e), str(e), type(e.__context__)


def same(name, *args, **kwargs):
    theirs = outcome(getattr(high_level, name), *args, **kwargs)
    mine = outcome(getattr(ours, name), *args, **kwargs)
    assert mine == theirs
    return mine


@pytest.mark.parametrize("name", ["extract_text", "extract_pages", "extract_text_to_fp"])
def test_signature(name):
    def parameters(module):
        found = inspect.signature(getattr(module, name)).parameters.values()
        return [(p.name, p.kind, p.default) for p in found]

    assert parameters(ours) == parameters(high_level)


def test_laparams_is_the_original_class():
    assert ours.LAParams is LAParams
    with pytest.raises(AttributeError):
        _ = ours.missing


@pytest.mark.parametrize("kind", ["str", "Path", "stream"])
def test_text_does_not_import_the_original(tmp_path, kind):
    path = tmp_path / "four.pdf"
    path.write_bytes(FOUR_PAGES)
    source = {"str": repr(str(path)), "Path": f"pathlib.Path({str(path)!r})", "stream": f"open({str(path)!r}, 'rb')"}
    code = f"""
import pathlib, sys
from pdfminer_rs.pdfminer import extract_text
text = extract_text({source[kind]})
assert not [name for name in sys.modules if name.split(".")[0] == "pdfminer"]
sys.stdout.buffer.write(text.encode())
"""
    env = {**os.environ, "PYTHONPATH": str(pathlib.Path(ours.__file__).parents[2])}
    run = subprocess.run([sys.executable, "-c", code], env=env, capture_output=True)
    assert (run.stderr, run.stdout.decode()) == (b"", high_level.extract_text(path))


@pytest.mark.parametrize("source", [None, 3, b"bytes.pdf", "missing.pdf", "nul\0.pdf", pathlib.Path("missing.pdf")])
def test_unusable_sources(source):
    same("extract_text", source)


SELECTIONS = [
    {},
    {"maxpages": 1},
    {"maxpages": 3},
    {"maxpages": -1},
    {"page_numbers": []},
    {"page_numbers": [3], "maxpages": 2},
    {"page_numbers": {0, 2}},
    {"page_numbers": range(1, 3), "maxpages": 2},
    {"page_numbers": (7,)},
    {"page_numbers": [True, 2.0]},
    {"page_numbers": {1: "x"}},
    {"page_numbers": 5},
    {"maxpages": 1.5},
    {"maxpages": "x"},
    {"password": b"bytes"},
    {"caching": False},
    {"caching": 0},
]


@pytest.mark.parametrize("selection", SELECTIONS, ids=repr)
@pytest.mark.parametrize("document", DOCUMENTS)
def test_extract_text_and_pages(fake, document, selection):
    data = DOCUMENTS[document]
    same("extract_text", io.BytesIO(data), **selection)

    def pages(module):
        got = []
        for page in module.extract_pages(io.BytesIO(data), **selection):
            got.append(canon(page))
        return got

    mine, theirs = outcome(pages, ours), outcome(pages, high_level)
    assert difference(mine, theirs) is None


def test_one_shot_page_numbers(fake):
    same("extract_text", io.BytesIO(FOUR_PAGES), page_numbers=iter(()))
    mine = ours.extract_text(io.BytesIO(FOUR_PAGES), page_numbers=iter([0, 1]))
    assert mine == high_level.extract_text(io.BytesIO(FOUR_PAGES), page_numbers=iter([0, 1]))


class Params(LAParams):
    pass


@pytest.mark.parametrize("laparams", [Params(), LAParams(boxes_flow=None), LAParams(all_texts=True)])
def test_laparams(fake, laparams):
    same("extract_text", io.BytesIO(FOUR_PAGES), laparams=laparams)


@pytest.mark.parametrize("bad", [5, None, b"x.pdf", "missing.pdf", pathlib.Path("missing.pdf")])
def test_bad_input(fake, bad):
    same("extract_text", bad)
    same_pages = [outcome(lambda m=m: list(m.extract_pages(bad))) for m in (ours, high_level)]
    assert same_pages[0] == same_pages[1]


def test_paths(fake, tmp_path):
    path = tmp_path / "a.pdf"
    path.write_bytes(FOUR_PAGES)
    assert same("extract_text", path) == same("extract_text", str(path))
    pages = ours.extract_pages(path)
    next(pages)
    pages.close()
    path.unlink()


def test_caller_keeps_the_file(fake):
    file = io.BytesIO(b"junk" * 3 + FOUR_PAGES)
    file.seek(5)
    same("extract_text", file)
    assert not file.closed
    text_file = io.StringIO("%PDF")
    same("extract_text", text_file)
    closed = io.BytesIO(FOUR_PAGES)
    closed.close()
    same("extract_text", closed)


def test_extract_pages_is_lazy(fake, tmp_path):
    assert inspect.isgeneratorfunction(ours.extract_pages)
    ours.extract_pages("missing.pdf")

    def closes_early(module, file):
        for _ in module.extract_pages(file):
            file.close()

    path = tmp_path / "a.pdf"
    path.write_bytes(FOUR_PAGES + b"%" * 9000)
    for make in (lambda: io.BytesIO(FOUR_PAGES), lambda: open(path, "rb")):
        mine, theirs = (outcome(closes_early, m, make()) for m in (ours, high_level))
        assert mine[:2] == theirs[:2] == ("raised", ValueError)


class Writer:
    """An opaque sink that records each write and can refuse one."""

    def __init__(self, fail_at=None):
        self.writes = []
        self.fail_at = fail_at

    def write(self, data):
        if len(self.writes) == self.fail_at:
            raise OSError("full")
        self.writes.append(data)


def wrapper(encoding, **kwargs):
    return lambda: io.TextIOWrapper(io.BytesIO(), encoding=encoding, **kwargs)


SINKS = {
    "string": io.StringIO,
    "string-universal": lambda: io.StringIO(newline=None),
    "bytes": io.BytesIO,
    "utf8": wrapper("utf-8"),
    "ascii": wrapper("ascii"),
    "ascii-replace": wrapper("ascii", errors="replace", newline="\r\n"),
    "utf16": wrapper("utf-16"),
    "opaque": Writer,
    "opaque-failing": lambda: Writer(fail_at=6),
    "codecs": lambda: codecs.getwriter("utf-8")(io.BytesIO()),
}


def contents(sink):
    if isinstance(sink, Writer):
        return sink.writes
    if isinstance(sink, io.TextIOWrapper):
        try:
            sink.flush()
        except UnicodeError as e:
            return str(e)
        return sink.buffer.getvalue()
    return sink.getvalue()


def same_output(data, make_sink, **options):
    results = []
    for module in (ours, high_level):
        sink = make_sink()
        returned = outcome(module.extract_text_to_fp, io.BytesIO(data), sink, **options)
        results.append((returned[:3], contents(sink)))
    assert results[0] == results[1]


OUTPUTS = [
    {"output_type": kind, "codec": codec, "laparams": laparams}
    for kind, codec, laparams in itertools.product(
        ["text", "html", "xml", "hocr", "tag", "nope"],
        ["utf-8", "", None, "ascii", "utf-16", "cp1252", "no-such-codec"],
        [None, LAParams()],
    )
]


@pytest.mark.parametrize("sink", SINKS)
@pytest.mark.parametrize("document", DOCUMENTS)
def test_extract_text_to_fp(fake, document, sink):
    for options in OUTPUTS:
        same_output(DOCUMENTS[document], SINKS[sink], **options)


@pytest.mark.parametrize(
    "options",
    [
        {"rotation": 90},
        {"rotation": -450},
        {"rotation": 1.0},
        {"scale": 2, "output_type": "html"},
        {"scale": 1.5, "output_type": "html", "layoutmode": "exact"},
        {"layoutmode": "loose", "output_type": "html"},
        {"strip_control": True, "output_type": "xml"},
        {"disable_caching": True},
        {"maxpages": 2, "page_numbers": [1, 3], "password": "x"},
        {"unknown": 1},
        {"output_type": []},
        {"password": None},
    ],
    ids=repr,
)
def test_options(fake, options):
    same_output(FOUR_PAGES, io.BytesIO, laparams=LAParams(), **options)


def test_output_dir(fake, tmp_path):
    same_output(FOUR_PAGES, io.BytesIO, output_dir=str(tmp_path / "images"))


def test_stdout(fake, monkeypatch):
    results = []
    for module, kind in itertools.product((ours, high_level), ("text", "xml", "html")):
        stdout = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")
        monkeypatch.setattr(sys, "stdout", stdout)
        module.extract_text_to_fp(io.BytesIO(FOUR_PAGES), stdout, output_type=kind)
        results.append(contents(stdout))
    assert results[:3] == results[3:]


def test_stats(fake):
    ours.extract_text(io.BytesIO(FOUR_PAGES))
    list(ours.extract_pages(io.BytesIO(FOUR_PAGES)))
    stats = ours.stats()
    declined = {"native": 0, "first": 1, "middle": 2, "last": 1, "all": 4, "open": 0}[fake]
    assert stats["native"] == (2 if fake == "native" else 0)
    assert stats["fallback"] == 2 - stats["native"]
    assert stats["fallback_pages"] == 2 * declined
    assert stats["native_pages"] == (0 if fake == "open" else 2 * (4 - declined))
    assert sum(stats["reasons"].values()) == (2 if fake == "open" else 2 * declined)
