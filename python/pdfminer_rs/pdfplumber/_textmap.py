"""`TextMap` on the native engine."""

from re import Match
from typing import Any

from pdfplumber.utils.text import TextMap as _TextMap

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._engine import DECLINES, STATS, Source, reason


class TextMap(_TextMap):
    """Holds letters natively; `tuples` is a list only once somebody reads it."""

    def __init__(
        self,
        native: _native.NativeTextMap,
        line_dir_render: str,
        char_dir_render: str,
        chars: "Source | list[dict[str, Any]]",
    ) -> None:
        self._native = native
        # The page's source, or a copy of the list of char dicts the map was made from.
        self._chars = chars
        self._tuples: list[tuple[str, Any]] | None = None
        self.line_dir_render = line_dir_render
        self.char_dir_render = char_dir_render
        self.as_string = native.as_string

    def _dicts(self, needed: bool) -> list[dict[str, Any]] | None:
        if isinstance(self._chars, list):
            return self._chars
        if self._chars.clean and not needed:
            return None
        return self._chars.char_dicts()

    @property
    def tuples(self) -> list[tuple[str, Any]]:
        if self._tuples is None:
            self._tuples = self._native.tuples(self._dicts(True))
        return self._tuples

    @tuples.setter
    def tuples(self, value: list[tuple[str, Any]]) -> None:
        self._tuples = value

    def match_to_dict(
        self,
        m: Match[str],
        main_group: int = 0,
        return_groups: bool = True,
        return_chars: bool = True,
    ) -> dict[str, Any]:
        if self._tuples is None:
            start, end = m.span(main_group)
            try:
                result, chars = self._native.span(
                    m.group(main_group), start, end, self._dicts(return_chars)
                )
            except DECLINES as e:
                STATS.decline(reason(e))
            else:
                if return_groups:
                    result["groups"] = m.groups()
                if return_chars:
                    result["chars"] = chars
                return result
        return super().match_to_dict(m, main_group, return_groups, return_chars)

    def extract_text_lines(
        self, strip: bool = True, return_chars: bool = True
    ) -> list[dict[str, Any]]:
        if self._tuples is None:
            try:
                unchanged = isinstance(self._chars, Source) and self._chars.clean
                return self._native.lines(
                    bool(strip), bool(return_chars), self._dicts(return_chars), unchanged
                )
            except DECLINES as e:
                STATS.decline(reason(e))
        return super().extract_text_lines(strip, return_chars)
