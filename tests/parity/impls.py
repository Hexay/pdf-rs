"""The implementations under comparison, behind one interface: the original in the variants of
variants.py, and pdfminer_rs."""

import importlib
import io
import sys
from pathlib import Path
from types import ModuleType
from typing import Any

import variants

NAMES = (*variants.NAMES, "pdfminer_rs")
_COUNTERS = ("native", "fallback", "native_pages", "fallback_pages")


class Implementation:
    def __init__(self, miner: Any, plumber: Any, converter: Any) -> None:
        self.miner = miner
        self.plumber = plumber
        self._converter = converter

    def before_group(self) -> None:
        pass

    def convert(self, path: Path) -> str:
        """markitdown's PDF converter on the file."""
        from markitdown import StreamInfo

        stream = io.BytesIO(path.read_bytes())
        return self._converter().convert(stream, StreamInfo(extension=".pdf")).markdown

    def stats(self) -> dict[str, Any] | None:
        """Cumulative counters, or None if the implementation has none."""
        return None


class Shuffled(Implementation):
    def before_group(self) -> None:
        self._ballast: list[Any] = []
        self._ballast = variants.shuffled_heap()


class PdfRs(Implementation):
    def __init__(self, miner: Any, plumber: Any, converter: Any, counted: list[Any]) -> None:
        super().__init__(miner, plumber, converter)
        self._counted = counted

    def stats(self) -> dict[str, Any]:
        total: dict[str, Any] = {name: 0 for name in _COUNTERS}
        reasons: dict[str, int] = {}
        for module in self._counted:
            snapshot = module.stats()
            for name in _COUNTERS:
                total[name] += snapshot.get(name, 0)
            for reason, count in snapshot.get("reasons", {}).items():
                reasons[reason] = reasons.get(reason, 0) + count
        return {**total, "reasons": reasons}


def _missing(name: str) -> Any:
    def fail(*_args: Any, **_kwargs: Any) -> Any:
        raise NotImplementedError(f"{name} does not exist yet")

    return fail


def _load_pdfminer_rs() -> Implementation:
    miner = importlib.import_module("pdfminer_rs.pdfminer")
    counted = [miner]
    try:
        plumber = importlib.import_module("pdfminer_rs.pdfplumber")
        counted.append(plumber)
    except ModuleNotFoundError as e:
        if e.name != "pdfminer_rs.pdfplumber":
            raise
        plumber = type("Missing", (), {"open": staticmethod(_missing("pdfminer_rs.pdfplumber"))})
    try:
        adapter = importlib.import_module("pdfminer_rs.markitdown")
        converter = adapter.PdfConverter
        if hasattr(adapter, "stats"):
            counted.append(adapter)
    except ModuleNotFoundError as e:
        if e.name != "pdfminer_rs.markitdown":
            raise
        converter = _missing("pdfminer_rs.markitdown")
    return PdfRs(miner, plumber, converter, counted)


def load(name: str) -> Implementation:
    # Only markitdown's file type detection uses it, and it loads the whole of onnxruntime.
    sys.modules.setdefault("magika", ModuleType("magika"))
    if name == "pdfminer_rs":
        return _load_pdfminer_rs()
    import pdfplumber
    from markitdown.converters import PdfConverter
    from pdfminer import high_level

    variants.prepare(name)
    kind = Shuffled if name == "shuffled" else Implementation
    return kind(high_level, pdfplumber, PdfConverter)


def stats_delta(before: dict[str, Any], after: dict[str, Any]) -> dict[str, Any]:
    delta: dict[str, Any] = {k: after[k] - before[k] for k in _COUNTERS if after[k] != before[k]}
    reasons = {
        reason: count - before["reasons"].get(reason, 0)
        for reason, count in after["reasons"].items()
        if count != before["reasons"].get(reason, 0)
    }
    return {**delta, "reasons": reasons} if reasons else delta
