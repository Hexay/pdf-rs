"""`extract_text_to_fp` on the native engine.

Everything is rendered before the first write, so a call that ends up declined has written
nothing and the original can redo it, partial output on errors included. What could make a joined
write differ from the original's many small ones is declined or written piece by piece.
"""

import codecs
import io
import sys
import tempfile
from collections.abc import Callable
from typing import Any

from pdfminer.converter import PDFConverter

from pdfminer_rs.pdfminer._session import Declined, Session, check_arguments, finish, selected
from pdfminer_rs.pdfminer._stats import STATS

_JOINED = (io.StringIO, io.TextIOWrapper, io.BytesIO, io.BufferedWriter, io.BufferedRandom)
# Encoding a joined string must equal joining the encoded pieces: no BOM, no shift state.
_STATELESS = ("utf-8", "ascii", "iso8859-1", "cp1252")


def _unwrapped(outfp: Any) -> Any:
    return outfp.file if type(outfp) is tempfile._TemporaryFileWrapper else outfp


def _is_binary(outfp: Any) -> bool:
    try:
        return PDFConverter._is_binary_stream(outfp)
    except Exception as e:
        raise Declined("output stream") from e


def _check_text_sink(sink: Any, text: str) -> None:
    if type(sink) is io.StringIO:
        # newline=None normalises "\r\n" within one write only.
        if "\r" in text and sink.__getstate__()[1] is None:
            raise Declined("newline translation")
    elif sink.encoding.lower() != "utf-8":
        try:
            text.encode(sink.encoding, sink.errors)
        except (UnicodeError, LookupError) as e:
            raise Declined("unencodable output") from e


def _codec_name(codec: str) -> str:
    try:
        name = codecs.lookup(codec).name
    except (LookupError, UnicodeError) as e:
        raise Declined("codec") from e
    if name not in _STATELESS:
        raise Declined("codec")
    return name


def _encode(text: str, codec: str) -> bytes:
    try:
        return text.encode(codec)
    except UnicodeError as e:
        raise Declined("codec") from e


def _prepare_text(session: Session, outfp: Any, args: tuple[Any, ...]) -> Callable[[], None]:
    binary = _is_binary(outfp)
    sink = _unwrapped(outfp)
    if type(sink) not in _JOINED:
        pieces: list[Any] = session.text_pieces(*args)
        if binary:
            pieces = [piece.encode() for piece in pieces]

        def write_pieces() -> None:
            for piece in pieces:
                outfp.write(piece)

        return write_pieces

    text: Any = session.text(*args)
    if binary:
        text = text.encode()
    else:
        _check_text_sink(sink, text)
    return lambda: outfp.write(text) if text else None


def _prepare_markup(
    session: Session,
    outfp: Any,
    output_type: str,
    codec: Any,
    args: tuple[Any, ...],
    options: tuple[Any, ...],
) -> Callable[[], None]:
    sink = _unwrapped(outfp)
    if type(sink) not in _JOINED:
        raise Declined("output stream")
    if codec is not None and type(codec) is not str:
        raise Declined("codec")
    if _is_binary(outfp) != bool(codec):
        raise Declined("codec does not fit the output stream")
    utf8 = bool(codec) and _codec_name(codec) == "utf-8"
    text: Any = session.markup(output_type, *args, codec or None, *options, utf8)
    if not codec:
        _check_text_sink(sink, text)
    elif not utf8:
        text = _encode(text, codec)
    return lambda: outfp.write(text)


def _prepare(
    inf: Any,
    outfp: Any,
    output_type: Any,
    codec: Any,
    laparams: Any,
    maxpages: Any,
    page_numbers: Any,
    password: Any,
    scale: Any,
    rotation: Any,
    layoutmode: Any,
    output_dir: Any,
    strip_control: Any,
    debug: Any,
    disable_caching: Any,
) -> tuple[Session, Callable[[], None]]:
    if output_dir or debug:
        raise Declined("output_dir" if output_dir else "debug")
    if type(output_type) is not str or output_type not in ("text", "xml", "html", "hocr"):
        raise Declined("output_type")
    if type(rotation) is not int:
        raise Declined("rotation type")
    if type(layoutmode) is not str or type(strip_control) is not bool:
        raise Declined("option type")
    if inf is outfp:
        raise Declined("shared stream")
    check_arguments(page_numbers, maxpages, password, disable_caching, laparams)
    if output_type != "text" and outfp == sys.stdout:
        outfp = getattr(sys.stdout, "buffer", None)

    session = Session(inf, password, not disable_caching)
    try:
        pagenos = list(selected(session.doc.page_count, page_numbers, maxpages))
        args = (pagenos, laparams, rotation % 360)
        if output_type == "text":
            write = _prepare_text(session, outfp, args)
        else:
            options = (scale, layoutmode, strip_control)
            write = _prepare_markup(session, outfp, output_type, codec, args, options)
    except BaseException:
        session.rewind()
        raise
    return session, write


def write_native(*args: Any) -> bool:
    """False when nothing was written and the original has to run."""
    try:
        session, write = _prepare(*args)
    except Declined as e:
        STATS.decline(str(e))
        finish(None)
        return False
    except Exception:
        # The original raised on one page; its rerun writes the earlier pages first.
        finish(None)
        return False
    finish(session)
    session.announce()
    write()
    return True
