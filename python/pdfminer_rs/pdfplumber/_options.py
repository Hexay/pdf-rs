"""Keyword arguments of pdfplumber's text functions, checked by its own classes."""

from collections.abc import Sequence
from typing import Any

from pdfplumber import utils
from pdfplumber.table import TableSettings
from pdfplumber.utils.text import WORD_EXTRACTOR_KWARGS, WordExtractor

from pdfminer_rs import _native


# Keys of a word; naming one in extra_attrs replaces the word's own value.
_WORD_KEYS = frozenset(
    "text x0 x1 top doctop bottom upright height width direction".split()
)


def word_options(
    kwargs: dict[str, Any], final: bool = False
) -> tuple[_native.WordOpts, list[str]]:
    """`WordExtractor(**kwargs)` as native options and its `extra_attrs`.

    `final` means that the words are the result, not the input of a further native step."""
    extractor = WordExtractor(**kwargs)
    extra_attrs = list(extractor.extra_attrs)
    if not final and not _WORD_KEYS.isdisjoint(extra_attrs):
        raise _native.NativeUnsupported("extra_attrs replace word values")
    return _native.WordOpts(extractor), extra_attrs


def text_word_options(kwargs: dict[str, Any]) -> tuple[_native.WordOpts, list[str]]:
    """As above, for functions that ignore keywords `WordExtractor` does not know."""
    if "chars" in kwargs:
        raise TypeError("got multiple values for argument 'chars'")
    return word_options({k: v for k, v in kwargs.items() if k in WORD_EXTRACTOR_KWARGS})


def explicit_edges(settings: TableSettings, orientation: str, bbox: Sequence[Any]) -> list[dict]:
    """The `explicit_*_lines` part of `TableFinder.get_edges`."""
    vertical = orientation == "v"
    name = "vertical" if vertical else "horizontal"
    lines = getattr(settings, f"explicit_{name}_lines")
    if getattr(settings, f"{name}_strategy") == "explicit" and len(lines) < 2:
        raise ValueError("fewer than two explicit lines")
    x0, top, x1, bottom = bbox
    if vertical:
        page = {"top": top, "bottom": bottom, "height": bottom - top, "orientation": "v"}
    else:
        page = {"x0": x0, "x1": x1, "width": x1 - x0, "orientation": "h"}
    start, end = ("x0", "x1") if vertical else ("top", "bottom")
    edges: list[dict[str, Any]] = []
    for line in lines or []:
        if isinstance(line, dict):
            edges += [e for e in utils.obj_to_edges(line) if e["orientation"] == orientation]
        else:
            edges.append({**page, start: line, end: line})
    return edges
