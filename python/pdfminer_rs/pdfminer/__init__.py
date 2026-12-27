"""`pdfminer.high_level` on the native engine.

Same signatures, results and exceptions as pdfminer.six. Whatever the native engine does not
reproduce exactly is done by the original library; `stats()` tells how often and why.
"""

from __future__ import annotations

import io
import sys
from contextlib import nullcontext

from pdfminer_rs.pdfminer._session import (
    DEFAULT_LAPARAMS,
    Declined,
    Session,
    check_arguments,
    finish,
    original_laparams,
    release_finished,
    selected,
)
from pdfminer_rs.pdfminer._stats import STATS

TYPE_CHECKING = False
if TYPE_CHECKING:
    from collections.abc import Container, Iterator
    from typing import Any, BinaryIO

    from pdfminer.layout import LAParams, LTPage
    from pdfminer.utils import AnyIO, FileOrName

__all__ = [
    "LAParams",
    "extract_pages",
    "extract_text",
    "extract_text_to_fp",
    "reset_stats",
    "stats",
]


def __getattr__(name: str) -> Any:
    if name != "LAParams":
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    from pdfminer.layout import LAParams

    return LAParams


def _open_filename(pdf_file: Any) -> Any:
    """`pdfminer.utils.open_filename`, which is imported only to report a wrong type."""
    pathlib = sys.modules.get("pathlib")
    if pathlib and isinstance(pdf_file, pathlib.PurePath):
        pdf_file = str(pdf_file)
    if isinstance(pdf_file, str):
        return open(pdf_file, "rb")
    if isinstance(pdf_file, io.IOBase):
        return nullcontext(pdf_file)
    from pdfminer.utils import open_filename

    return open_filename(pdf_file, "rb")


def stats() -> dict[str, Any]:
    """Counts since import or `reset_stats()`; see `_stats.Stats` for the meaning."""
    return STATS.snapshot()


def reset_stats() -> None:
    STATS.reset()


def _open(
    fp: Any, password: Any, page_numbers: Any, maxpages: Any, caching: Any, laparams: Any
) -> Session | None:
    try:
        check_arguments(page_numbers, maxpages, password, caching, laparams)
        session = Session(fp, password, caching)
    except Declined as e:
        STATS.decline(str(e))
        return None
    session.announce()
    return session


def extract_text_to_fp(
    inf: BinaryIO,
    outfp: AnyIO,
    output_type: str = "text",
    codec: str = "utf-8",
    laparams: LAParams | None = None,
    maxpages: int = 0,
    page_numbers: Container[int] | None = None,
    password: str = "",
    scale: float = 1.0,
    rotation: int = 0,
    layoutmode: str = "normal",
    output_dir: str | None = None,
    strip_control: bool = False,
    debug: bool = False,
    disable_caching: bool = False,
    **kwargs: Any,
) -> None:
    """See `pdfminer.high_level.extract_text_to_fp`."""
    from pdfminer_rs.pdfminer._output import write_native

    args = (
        inf,
        outfp,
        output_type,
        codec,
        laparams,
        maxpages,
        page_numbers,
        password,
        scale,
        rotation,
        layoutmode,
        output_dir,
        strip_control,
        debug,
        disable_caching,
    )
    if not write_native(*args):
        from pdfminer import high_level

        high_level.extract_text_to_fp(*args, **kwargs)


def extract_text(
    pdf_file: FileOrName,
    password: str = "",
    page_numbers: Container[int] | None = None,
    maxpages: int = 0,
    caching: bool = True,
    codec: str = "utf-8",
    laparams: LAParams | None = None,
) -> str:
    """See `pdfminer.high_level.extract_text`."""
    if laparams is None:
        laparams = DEFAULT_LAPARAMS

    with _open_filename(pdf_file) as fp:
        session = _open(fp, password, page_numbers, maxpages, caching, laparams)
        if session is None:
            finish(None)
            from pdfminer import high_level

            params = original_laparams(laparams)
            return high_level.extract_text(
                fp, password, page_numbers, maxpages, caching, codec, params
            )
        try:
            pagenos = list(selected(session.doc.page_count, page_numbers, maxpages))
            return session.text(pagenos, laparams)
        finally:
            finish(session)


def extract_pages(
    pdf_file: FileOrName,
    password: str = "",
    page_numbers: Container[int] | None = None,
    maxpages: int = 0,
    caching: bool = True,
    laparams: LAParams | None = None,
) -> Iterator[LTPage]:
    """See `pdfminer.high_level.extract_pages`."""
    if laparams is None:
        laparams = original_laparams(DEFAULT_LAPARAMS)

    with _open_filename(pdf_file) as fp:
        session = _open(fp, password, page_numbers, maxpages, caching, laparams)
        if session is None:
            finish(None)
            from pdfminer import high_level

            yield from high_level.extract_pages(
                fp, password, page_numbers, maxpages, caching, laparams
            )
            return
        try:
            pagenos = selected(session.doc.page_count, page_numbers, maxpages)
            for pageid, pageno in enumerate(pagenos, 1):
                if pageid > 1:
                    session.check_open()
                yield session.layout(pageno, pageid, laparams)
        finally:
            finish(session)
            release_finished(session)
