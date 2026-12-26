"""pdfplumber on the native engine: `import pdfminer_rs.pdfplumber as pdfplumber`.

Names not listed here come from pdfplumber itself.
"""

from typing import Any

import pdfplumber as _original

from pdfminer_rs.pdfplumber._engine import STATS
from pdfminer_rs.pdfplumber.page import CroppedPage, FilteredPage, Page
from pdfminer_rs.pdfplumber.pdf import PDF
from pdfminer_rs.pdfplumber.table import Table

__all__ = ["PDF", "CroppedPage", "FilteredPage", "Page", "Table", "open", "reset_stats", "stats"]

open = PDF.open


def stats() -> dict[str, Any]:
    """How many calls and page layouts the native engine answered, and why it declined others."""
    return STATS.snapshot()


def reset_stats() -> None:
    STATS.reset()


def __getattr__(name: str) -> Any:
    return getattr(_original, name)
