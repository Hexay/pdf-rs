"""Fake `pdfminer_rs.pdfminer`."""

from collections.abc import Iterator
from typing import Any

from pdfminer import high_level
from pdfminer.layout import LTChar

from pdfminer_rs import FAULT, Counters, bend_number, misbehave

_COUNTERS = Counters()
stats = _COUNTERS.stats


def _first_char(node: Any) -> Any:
    if isinstance(node, LTChar):
        return node
    for child in getattr(node, "_objs", ()):
        if (found := _first_char(child)) is not None:
            return found
    return None


def extract_text(*args: Any, **kwargs: Any) -> str:
    _COUNTERS.count()
    misbehave()
    text = high_level.extract_text(*args, **kwargs)
    return text + "\n" if FAULT == "text" else text


def extract_pages(*args: Any, **kwargs: Any) -> Iterator[Any]:
    misbehave()
    for page in high_level.extract_pages(*args, **kwargs):
        char = _first_char(page)
        if char is not None:
            char.x0 = bend_number(char.x0)
            char.matrix = tuple(map(bend_number, char.matrix))
        yield page
    _COUNTERS.count()


def extract_text_to_fp(*args: Any, **kwargs: Any) -> None:
    misbehave()
    high_level.extract_text_to_fp(*args, **kwargs)
    _COUNTERS.count()
