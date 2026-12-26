"""`Table` with a native `extract`."""

from typing import Any

from pdfplumber.table import Table as _Table

from pdfminer_rs import _native
from pdfminer_rs.pdfplumber._engine import either
from pdfminer_rs.pdfplumber._options import text_word_options


class Table(_Table):
    def extract(self, **kwargs: Any) -> list[list[str | None]]:
        return either(self._native_extract, super().extract, kwargs)

    def _native_extract(self, **kwargs: Any) -> list[list[str | None]]:
        if type(self) is not Table:
            raise _native.NativeUnsupported("Table subclass")
        words, extra_attrs = text_word_options(kwargs)
        if "layout" in kwargs:
            # Every cell sets these for itself.
            kwargs.update(layout_width=0, layout_height=0, layout_bbox=self.bbox)
        options = _native.ExtractOpts(kwargs, words)
        chars, _ = self.page._char_input(extra_attrs)
        return _native.extract_table(self.cells, chars, options)
