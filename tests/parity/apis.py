"""What gets compared: every group is a generator of (section, unit, items).

A group is one call sequence on one open document and is run, timed and limited as a whole. A
section is one API or option set and a unit is normally one page. Items are strings; two units
are equal when their items are. An exception is a result like any other.
"""

import io
import re
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import Any

from canon import Canon, exception, output_lines, text_lines
from impls import Implementation
from pdfminer.layout import LAParams

Unit = tuple[str, str, list[str]]
Group = Callable[[Implementation, Path], Iterator[Unit]]

# Zero-based. Large documents are sampled except by miner.text and markitdown.
LAYOUT_PAGES = [*range(20), 39, 79, 159, 319, 639]
MARKUP_PAGES = [*range(8), 39, 159]
PLUMBER_PAGES = [*range(6), 11, 39, 159]


# Applied to every group but markitdown, which takes none and so covers the wrong-password path.
PASSWORDS = {
    r"(aes|rc4)-\d+": "foo",
    r"password-example": "test",
    r"encrypted_hello_world": "h\u00f4tel",
    r"libreoffice-writer-password": "openpassword",
    r"pr6531_": "asdfasdf",
    r"issue15893": "test",
}


def password(path: Path) -> str:
    name = path.name.partition("-")[2]  # corpus names start with the hash
    return next((value for start, value in PASSWORDS.items() if re.match(start, name)), "")


def _error(e: BaseException) -> list[str]:
    return ["exception", exception(e)]


def _attempt(function: Callable[[], list[str]]) -> list[str]:
    try:
        return function()
    except Exception as e:  # noqa: BLE001
        return _error(e)


def miner_text(impl: Implementation, path: Path) -> Iterator[Unit]:
    text = lambda: impl.miner.extract_text(str(path), password(path))  # noqa: E731
    yield "miner.text", "all", _attempt(lambda: text_lines(text()))


def miner_text_options(impl: Implementation, path: Path) -> Iterator[Unit]:
    """The layout branches that the defaults never reach."""
    laparams = LAParams(boxes_flow=None, detect_vertical=True, all_texts=True, line_margin=0.3)
    text = lambda: impl.miner.extract_text(  # noqa: E731
        str(path), password(path), LAYOUT_PAGES, laparams=laparams, caching=False
    )
    yield "miner.text_options", "all", _attempt(lambda: text_lines(text()))


def _pages(impl: Implementation, path: Path, section: str, laparams: Any) -> Iterator[Unit]:
    number = 0
    try:
        for page in impl.miner.extract_pages(
            str(path), password(path), page_numbers=LAYOUT_PAGES, laparams=laparams
        ):
            number += 1
            yield section, f"p{number}", list(Canon().layout(page))
    except Exception as e:  # noqa: BLE001
        yield section, f"p{number + 1}", _error(e)
    yield section, "count", [str(number)]


def miner_pages(impl: Implementation, path: Path) -> Iterator[Unit]:
    yield from _pages(impl, path, "miner.pages", None)


def miner_pages_all_texts(impl: Implementation, path: Path) -> Iterator[Unit]:
    laparams = LAParams(detect_vertical=True, all_texts=True)
    yield from _pages(impl, path, "miner.pages_all_texts", laparams)


def _markup(output_type: str, **options: Any) -> Group:
    section = f"miner.{output_type}"

    def group(impl: Implementation, path: Path) -> Iterator[Unit]:
        out = io.BytesIO()
        error = ["ok"]
        with open(path, "rb") as fp:
            try:
                impl.miner.extract_text_to_fp(
                    fp,
                    out,
                    output_type=output_type,
                    password=password(path),
                    page_numbers=MARKUP_PAGES,
                    laparams=LAParams(),
                    **options,
                )
            except Exception as e:  # noqa: BLE001
                error = _error(e)
        yield section, "error", error
        yield section, "output", output_lines(out.getvalue())

    return group


WORD_OPTIONS: dict[str, dict[str, Any]] = {
    "words": {},
    "words_blank": {"keep_blank_chars": True, "return_chars": True},
    "words_flow": {"use_text_flow": True, "extra_attrs": ["fontname", "size"]},
    "words_ratio": {
        "x_tolerance_ratio": 0.15,
        "split_at_punctuation": True,
        "expand_ligatures": False,
    },
    "words_dirs": {"line_dir": "rtl", "char_dir": "ttb", "x_tolerance": 1, "y_tolerance": 5.5},
}
TEXT_TABLES = {"vertical_strategy": "text", "horizontal_strategy": "text"}
MIXED_TABLES = {
    "vertical_strategy": "text",
    "horizontal_strategy": "lines_strict",
    "snap_tolerance": 5,
    "text_x_tolerance": 1.5,
}


def _page_facts(page: Any, canon: Canon) -> list[str]:
    boxes = ("bbox", "mediabox", "cropbox", "width", "height", "rotation", "initial_doctop")
    annots = [{k: v for k, v in a.items() if k != "data"} for a in page.annots]
    return [canon({name: getattr(page, name) for name in boxes}), *map(canon, annots)]


def _finder(page: Any, canon: Canon) -> list[str]:
    finder = page.debug_tablefinder()
    points = [[point, len(e["v"]), len(e["h"])] for point, e in finder.intersections.items()]
    tables = [[table.bbox, table.cells] for table in finder.tables]
    return [canon.record(x) for x in [*finder.edges, *points, *finder.cells, *tables]]


def _rows(tables: list[Any], canon: Canon) -> list[str]:
    return [canon.record(row) for table in tables for row in [len(table), *table]]


def _crop(page: Any, canon: Canon) -> list[str]:
    x0, top, x1, bottom = page.bbox
    middle = (x0 + (x1 - x0) / 4, top, x1 - (x1 - x0) / 3, (top + bottom) / 2)
    cropped = page.crop(middle)
    within = page.within_bbox(middle)
    objects = [o for kind in cropped.objects.values() for o in kind]
    return [
        *map(canon.plumber_object, objects),
        str(len(within.chars)),
        *text_lines(cropped.extract_text()),
    ]


def _page_sections(page: Any, canon: Canon) -> Iterator[tuple[str, Callable[[], list[str]]]]:
    def objects(kinds: str) -> list[str]:
        found = [getattr(page, kind) for kind in kinds.split()]
        return [canon.plumber_object(o) for objs in found for o in objs]

    def words(options: dict[str, Any]) -> list[str]:
        return [canon.record(w) for w in page.extract_words(**options)]

    yield "facts", lambda: _page_facts(page, canon)
    yield "chars", lambda: objects("chars")
    yield "shapes", lambda: [canon(list(page.objects)), *objects("rects lines curves images")]
    yield "edges", lambda: [canon.record(e) for e in page.edges]
    for name, options in WORD_OPTIONS.items():
        yield name, lambda options=options: words(options)
    yield "text", lambda: text_lines(page.extract_text())
    yield "text_layout", lambda: text_lines(page.extract_text(layout=True))
    yield "text_simple", lambda: text_lines(page.extract_text_simple())
    yield "text_lines", lambda: [canon.record(t) for t in page.extract_text_lines()]
    yield (
        "search",
        lambda: [canon.record(m) for m in page.search(re.compile(r"(\w)\w+ (\S+)"))],
    )
    yield "crop", lambda: _crop(page, canon)
    yield "dedupe", lambda: [canon.plumber_object(c) for c in page.dedupe_chars().chars]
    yield "finder", lambda: _finder(page, canon)
    yield "tables", lambda: _rows(page.extract_tables(), canon)
    yield "tables_text", lambda: _rows(page.extract_tables(TEXT_TABLES), canon)
    yield "tables_mixed", lambda: _rows(page.extract_tables(MIXED_TABLES), canon)


def _object_kinds(page: Any, canon: Canon) -> Iterator[tuple[str, Callable[[], list[str]]]]:
    """With laparams, containers and annotations of the layout tree become objects too."""

    def every() -> list[str]:
        found = [canon.plumber_object(o) for objs in page.objects.values() for o in objs]
        return [canon(list(page.objects)), *found]

    yield "objects", every
    yield "text", lambda: text_lines(page.extract_text())


def _plumber(prefix: str, sections: Callable[..., Any], **options: Any) -> Group:
    pages = [n + 1 for n in PLUMBER_PAGES]

    def group(impl: Implementation, path: Path) -> Iterator[Unit]:
        try:
            pdf = impl.plumber.open(str(path), pages=pages, password=password(path), **options)
        except Exception as e:  # noqa: BLE001
            yield f"{prefix}.open", "open", _error(e)
            return
        yield f"{prefix}.open", "open", _attempt(lambda: [Canon()(pdf.metadata)])
        try:
            opened = pdf.pages
        except Exception as e:  # noqa: BLE001
            yield f"{prefix}.open", "pages", _error(e)
            pdf.stream.close()
            return
        yield f"{prefix}.open", "pages", [str(len(opened))]
        for page in opened:
            for name, run in sections(page, Canon()):
                yield f"{prefix}.{name}", f"p{page.page_number}", _attempt(run)
            page.close()
        pdf.close()

    return group


def markitdown(impl: Implementation, path: Path) -> Iterator[Unit]:
    yield "markitdown", "all", _attempt(lambda: text_lines(impl.convert(path)))


GROUPS: dict[str, Group] = {
    "miner.text": miner_text,
    "miner.text_options": miner_text_options,
    "miner.pages": miner_pages,
    "miner.pages_all_texts": miner_pages_all_texts,
    "miner.xml": _markup("xml", strip_control=True),
    "miner.html": _markup("html"),
    "miner.hocr": _markup("hocr"),
    "plumber": _plumber("plumber", _page_sections),
    "plumber_la": _plumber("plumber_la", _object_kinds, laparams={}, unicode_norm="NFKC"),
    "markitdown": markitdown,
}
# Groups that run layout analysis, the only code whose output can depend on addresses.
LAYOUT_GROUPS = tuple(g for g in GROUPS if g != "plumber")
