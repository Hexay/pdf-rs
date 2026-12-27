"""Compares an installed pdfminer-rs with the original libraries on small built-in PDFs.

Usage: python -P tools/check_install.py
"""

import io
import sys
from pathlib import Path

import markitdown
import pdfplumber
from pdfminer import high_level

import pdfminer_rs
import pdfminer_rs.markitdown
import pdfminer_rs.pdfminer
import pdfminer_rs.pdfplumber

ROOT = Path(__file__).resolve().parent.parent
sys.path.append(str(ROOT / "tests/pyplumber"))

from plumber_samples import GRID, PROSE, pdf  # noqa: E402


def xml(library, data: bytes) -> str:
    out = io.BytesIO()
    library.extract_text_to_fp(io.BytesIO(data), out, output_type="xml")
    return out.getvalue().decode()


def plumbed(library, data: bytes) -> list:
    with library.open(io.BytesIO(data)) as document:
        return [(p.extract_text(), p.extract_words(), p.extract_tables(), p.chars) for p in document.pages]


def markdown(native: bool, data: bytes) -> str:
    converter = markitdown.MarkItDown()
    if native:
        pdfminer_rs.markitdown.register(converter)
    return converter.convert_stream(io.BytesIO(data), file_extension=".pdf").markdown


def direct(data: bytes) -> str:
    return pdfminer_rs.markitdown.convert(io.BytesIO(data))


def main() -> None:
    package = Path(pdfminer_rs.__file__)
    if package.is_relative_to(ROOT / "python"):
        raise SystemExit(f"testing the checkout, not an installed package: {package}")
    data = pdf(PROSE, GRID)
    miner, plumber = pdfminer_rs.pdfminer, pdfminer_rs.pdfplumber
    checks = {
        "text": (miner.extract_text(io.BytesIO(data)), high_level.extract_text(io.BytesIO(data))),
        "xml": (xml(miner, data), xml(high_level, data)),
        "pdfplumber": (plumbed(plumber, data), plumbed(pdfplumber, data)),
        "markitdown": (markdown(True, data), markdown(False, data)),
        "markitdown.convert": (direct(data), markdown(False, data)),
    }
    for name, (ours, original) in checks.items():
        if not original or repr(ours) != repr(original):
            raise SystemExit(f"{name}: differs from the original\n{ours!r}\n{original!r}")
    for module in (miner, plumber):
        counts = module.stats()
        if not counts["native"] or counts["fallback"]:
            raise SystemExit(f"{module.__name__}: not native: {counts}")
    print(f"pdfminer-rs {pdfminer_rs.__version__} equals the originals: {', '.join(checks)}")


if __name__ == "__main__":
    main()
