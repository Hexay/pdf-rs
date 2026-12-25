# pdf-rs

Fast, drop-in replacements for the slow parts of [pdfminer.six](https://github.com/pdfminer/pdfminer.six)
and [pdfplumber](https://github.com/jsvine/pdfplumber), written in Rust, with an adapter for
[markitdown](https://github.com/microsoft/markitdown).

Same API, same output, 21 to 154 times less CPU time.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/speedup-dark.svg">
  <img alt="Bar chart of the speedup over the original library for seven calls; the values are in the Benchmarks table" src="docs/images/speedup-light.svg">
</picture>

## Install

Requires Python 3.11 or later and a [Rust toolchain](https://rustup.rs).

```sh
pip install ".[plumber,markitdown]"
```

Leave out the extras you don't need.

## Usage

**pdfminer.six**

```python
from pdf_rs.pdfminer import extract_text

text = extract_text("report.pdf")
```

**pdfplumber**

```python
import pdf_rs.pdfplumber as pdfplumber

with pdfplumber.open("report.pdf") as pdf:
    tables = pdf.pages[0].extract_tables()
```

**markitdown**

```python
from markitdown import MarkItDown
import pdf_rs.markitdown

md = MarkItDown()
pdf_rs.markitdown.register(md)
print(md.convert("report.pdf").markdown)
```

## Benchmarks

| Library | Call | Original | pdf-rs | Speedup |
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

See [compatibility](docs/COMPATIBILITY.md) for supported versions and known differences, and
[the parity harness](docs/PARITY.md) for how it is tested.

## License

[MIT](LICENSE). Based on pdfminer.six, pdfplumber and markitdown; see
[third-party notices](THIRD-PARTY-NOTICES.md).
