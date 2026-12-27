"""Counters behind `pdfminer_rs.pdfminer.stats()`."""

from __future__ import annotations

import threading
from collections import Counter

TYPE_CHECKING = False
if TYPE_CHECKING:
    from typing import Any


class Stats:
    """`native` and `fallback` count calls; a call that needed the original for even one page is
    a fallback. The `_pages` counters say how many pages each engine produced in calls that
    opened natively. `reasons` has one entry per declined call or page."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.reset()

    def reset(self) -> None:
        with self._lock:
            self._counts: Counter[str] = Counter()
            self._reasons: Counter[str] = Counter()

    def add(self, **counts: int) -> None:
        with self._lock:
            self._counts.update(counts)

    def decline(self, reason: str) -> None:
        with self._lock:
            self._reasons[reason] += 1

    def snapshot(self) -> dict[str, Any]:
        with self._lock:
            names = ("native", "fallback", "native_pages", "fallback_pages")
            return {**{name: self._counts[name] for name in names}, "reasons": dict(self._reasons)}


STATS = Stats()
