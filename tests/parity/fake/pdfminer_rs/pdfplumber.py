"""Fake `pdfminer_rs.pdfplumber`."""

from typing import Any

import pdfplumber

from pdfminer_rs import FAULT, Counters

_COUNTERS = Counters()
stats = _COUNTERS.stats


class Page(pdfplumber.page.Page):
    def extract_words(self, **kwargs: Any) -> Any:
        _COUNTERS.count()
        words = super().extract_words(**kwargs)
        if FAULT == "order":
            return [dict(reversed(word.items())) for word in words]
        return words


def open(*args: Any, **kwargs: Any) -> Any:  # noqa: A001
    _COUNTERS.count()
    pdf = pdfplumber.open(*args, **kwargs)
    for page in pdf.pages:
        page.__class__ = Page
    return pdf
