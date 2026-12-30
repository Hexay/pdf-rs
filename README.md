# pdfminer-rs

[![PyPI](https://img.shields.io/pypi/v/pdfminer-rs)](https://pypi.org/project/pdfminer-rs/)
[![Python versions](https://img.shields.io/pypi/pyversions/pdfminer-rs)](https://pypi.org/project/pdfminer-rs/)
[![CI](https://github.com/Hexay/pdfminer-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Hexay/pdfminer-rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/pypi/l/pdfminer-rs)](https://github.com/Hexay/pdfminer-rs/blob/main/LICENSE)

Fast, drop-in replacements for the slow parts of [pdfminer.six](https://github.com/pdfminer/pdfminer.six)
and [pdfplumber](https://github.com/jsvine/pdfplumber), written in Rust, with an adapter for
[markitdown](https://github.com/microsoft/markitdown).

Same API, same output, 21 to 154 times less CPU time.

<p align="center">
  <img src="https://raw.githubusercontent.com/Hexay/pdfminer-rs/main/docs/images/speedup.svg" width="720"
       alt="Bar chart of CPU time for the original libraries and pdfminer-rs; the values are in the Benchmarks table">
</p>

## Install

From [PyPI](https://pypi.org/project/pdfminer-rs/), with the extras you need:

| To replace | Install |
|---|---|
| pdfminer.six | `pip install pdfminer-rs` |
| pdfplumber | `pip install "pdfminer-rs[plumber]"` |
| markitdown's PDF converter | `pip install "pdfminer-rs[markitdown]"` |

Requires Python 3.11 or later. There are wheels for Linux and macOS (x86-64 and ARM) and Windows
(x86-64); anywhere else, pip builds it with a [Rust toolchain](https://rustup.rs).

## Usage

**pdfminer.six**

```python
from pdfminer_rs.pdfminer import extract_text

text = extract_text("report.pdf")
```

**pdfplumber**

```python
import pdfminer_rs.pdfplumber as pdfplumber

with pdfplumber.open("report.pdf") as pdf:
    tables = pdf.pages[0].extract_tables()
```

**markitdown**

```python
import pdfminer_rs.markitdown

print(pdfminer_rs.markitdown.convert("report.pdf"))
```

This starts much faster than `MarkItDown`, because it loads only the PDF part. To speed up PDFs in a
`MarkItDown` that also handles other formats:

```python
from markitdown import MarkItDown
import pdfminer_rs.markitdown

md = MarkItDown()
pdfminer_rs.markitdown.register(md)
```

## Benchmarks

| Library | Call | Original | pdfminer-rs | Speedup |
|---|---|---:|---:|---:|
| pdfminer.six | `extract_text` | 71.5 s | 0.46 s | 154x |
| pdfminer.six | `extract_pages` | 71.8 s | 3.35 s | 21x |
| pdfminer.six | XML export | 62.3 s | 1.87 s | 33x |
| pdfplumber | `extract_text` | 104.8 s | 0.79 s | 132x |
| pdfplumber | `extract_words` | 102.6 s | 0.98 s | 104x |
| pdfplumber | `extract_tables` | 106.4 s | 0.75 s | 142x |
| markitdown | `convert` | 115.0 s | 1.25 s | 92x |

Total CPU time for seven real documents, from a 15-page paper to NIST SP 800-53, on Linux with
Python 3.12, without starting Python and importing the library. Reproduce with
`python tools/bench.py FILE...`.

For a small file, starting up is most of the work. Whole scripts, from launching Python to the
result, on Windows:

| Document | Task | Original | pdfminer-rs | Speedup |
|---|---|---:|---:|---:|
| 4 pages | pdfminer.six text | 0.23 s | 0.04 s | 5.6x |
| | pdfplumber tables | 0.26 s | 0.21 s | 1.2x |
| | markitdown | 1.12 s | 0.08 s | 14x |
| 36 pages | pdfminer.six text | 1.08 s | 0.05 s | 20x |
| | pdfplumber tables | 1.61 s | 0.20 s | 7.9x |
| | markitdown | 2.52 s | 0.11 s | 24x |
| 142 pages | pdfminer.six text | 19.1 s | 0.19 s | 99x |
| | pdfplumber tables | 36.0 s | 0.50 s | 72x |
| | markitdown | 35.0 s | 0.52 s | 68x |

The markitdown rows use `pdfminer_rs.markitdown.convert`. Reproduce with
`python tools/bench_scripts.py FILE...`.

## Accuracy

Output was compared with the original libraries on 2,336 PDFs, with no differences beyond names that
the originals derive from memory addresses. Input the engine can't reproduce exactly is handed to the
original library.

See [compatibility](https://github.com/Hexay/pdfminer-rs/blob/main/docs/COMPATIBILITY.md) for supported versions and known differences, and
[the parity harness](https://github.com/Hexay/pdfminer-rs/blob/main/docs/PARITY.md) for how it is tested.

## License

[MIT](https://github.com/Hexay/pdfminer-rs/blob/main/LICENSE). Based on pdfminer.six, pdfplumber and markitdown; see
[third-party notices](https://github.com/Hexay/pdfminer-rs/blob/main/THIRD-PARTY-NOTICES.md).
