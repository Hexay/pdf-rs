"""Charges native pages to the budgets of markitdown's _pdf_limits.py."""

from collections.abc import Callable
from typing import Any

from pdfminer_rs import _native

_CHAR_LIMIT = "char limit"


def render(budget: Any, layout: Callable[[int], _native.ObjectSet]) -> _native.ObjectSet:
    """`layout(max_chars)`, charged to the budget like a pass of `_BoundedCharacters`."""
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    try:
        native = layout(min(per_page, total))
    except _native.NativeUnsupported as e:
        if str(e) == _CHAR_LIMIT:
            _exceed(budget, per_page <= total)
        raise
    budget.characters += native.char_count
    return native


def charge(budget: Any, chars: int) -> None:
    per_page = budget.limits.max_chars_per_page
    total = budget.limits.max_total_chars - budget.characters
    if chars > min(per_page, total):
        _exceed(budget, per_page <= total)
    budget.characters += chars


def _exceed(budget: Any, per_page: bool) -> None:
    scope = "per-page" if per_page else "total"
    budget.fail(f"PDF {scope} character limit exceeded")
