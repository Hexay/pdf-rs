# pdfminer-rs

Fast, drop-in replacements for the slow parts of [pdfminer.six](https://github.com/pdfminer/pdfminer.six)
and [pdfplumber](https://github.com/jsvine/pdfplumber), written in Rust, with an adapter for
[markitdown](https://github.com/microsoft/markitdown).

Same API, same output, 21 to 154 times less CPU time.

<p align="center">
  <img src="https://raw.githubusercontent.com/Hexay/pdfminer-rs/main/docs/images/speedup.svg" width="720"
       alt="Bar chart of CPU time for the original libraries and pdfminer-rs; the values are in the Benchmarks table">
</p>

## Install

```sh
pip install "pdfminer-rs[plumber,markitdown]"
```

Leave out the extras you don't need. Requires Python 3.11 or later. There are wheels for Linux and
macOS (x86-64 and ARM) and Windows (x86-64); anywhere else, pip builds it with a
[Rust toolchain](https://rustup.rs).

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
from markitdown import MarkItDown
import pdfminer_rs.markitdown

md = MarkItDown()
pdfminer_rs.markitdown.register(md)
print(md.convert("report.pdf").markdown)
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
Python 3.12. Reproduce with `python tools/bench.py FILE...`.

## Accuracy

Output was compared with the original libraries on 2,336 PDFs, with no differences beyond names that
the originals derive from memory addresses. Input the engine can't reproduce exactly is handed to the
original library.

See [compatibility](https://github.com/Hexay/pdfminer-rs/blob/main/docs/COMPATIBILITY.md) for supported versions and known differences, and
[the parity harness](https://github.com/Hexay/pdfminer-rs/blob/main/docs/PARITY.md) for how it is tested.

## License

[MIT](https://github.com/Hexay/pdfminer-rs/blob/main/LICENSE). Based on pdfminer.six, pdfplumber and markitdown; see
[third-party notices](https://github.com/Hexay/pdfminer-rs/blob/main/THIRD-PARTY-NOTICES.md).
