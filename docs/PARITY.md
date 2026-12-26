# Parity harness

Decides whether pdfminer_rs returns exactly what pdfminer.six, pdfplumber and markitdown return.
Code: `tests/parity/`. Data: `corpus/` in the main checkout (git-ignored; override with `--corpus` or
`PARITY_CORPUS`). `PY` below stands for `python -P` in the environment from Setup.

## Setup

Python 3.12, Rust and git are needed. In a virtual environment, from the repository root:

```
pip install pdfminer.six==20260107 pdfplumber==0.11.11 "markitdown[pdf]==0.1.10" pytest
python tools/build_native.py --release
git clone --branch 20260107 https://github.com/pdfminer/pdfminer.six ../upstream/pdfminer.six
git clone --branch v0.11.11 https://github.com/jsvine/pdfplumber ../upstream/pdfplumber
git clone --branch v0.1.10 https://github.com/microsoft/markitdown ../upstream/markitdown
```

The tests read their sample PDFs from these checkouts. Set `PDFMINER_RS_UPSTREAM` to keep them somewhere
other than `../upstream`. Then collect the corpus and build the oracle, both described below.

## Daily use

```
PY tests/parity/run.py                          # whole corpus, pdfminer_rs from this checkout's python/
PY tests/parity/run.py --sample 20              # every 20th file
PY tests/parity/run.py --file pdffill issue-71  # path, hash or origin contains one of these
PY tests/parity/run.py --api miner.xml plumber  # group name prefixes
PY tests/parity/run.py --failed --verbose       # only what mismatched last time, every example
PY tests/parity/run.py --impl original          # the original against its own cache
PY tests/parity/upstream_suites.py              # upstream's test suites on pdfminer_rs
```

`--python-path` points at another checkout's `python/`. Exit status 1 means at least one mismatch.
A whole run takes several minutes; run it in the background with its output in a file. Rebuild the
extension after every pull: new Python files on an old `_native` show up as mass mismatches.

## Verdicts

One verdict per file and section (a section is one API or option set, see `apis.py`):

| Verdict | Meaning |
|---|---|
| native | equal, and pdfminer_rs's counters show native code and no fallback |
| fallback | equal, but the original library produced at least part of it; reasons are listed |
| uncounted | equal, but no counter moved, so nothing is known about native code (inherited members, or a missing `count`) |
| explained | equal only to another run of the original, which disagrees with itself on this file |
| mismatch | anything else, a crash, hang, memory overrun or extra warning included |
| no oracle | the original exceeded the limits, so there is nothing to compare with |

Only `native` is evidence for the port. Mismatches are grouped by the first difference: section,
node type, key, and whether an int met a float or only the last digits differ.

## What pdfminer_rs has to provide

- `pdfminer_rs.pdfminer`: `extract_text`, `extract_pages`, `extract_text_to_fp`, `stats`.
- `pdfminer_rs.pdfplumber`: `open`, `PDF`, `stats`.
- `pdfminer_rs.markitdown`: `PdfConverter`, and `stats` unless it counts in the other two.

`stats()` returns cumulative `native`, `fallback`, `native_pages`, `fallback_pages` and
`reasons` (text to count). Missing keys count as zero. The harness takes differences around every
section, so each public call must count itself when it finishes.

## Exactness

Results become text through `repr`, which is one-to-one for ints, floats, bools and strings and
keeps dict order and list against tuple; `canon.py` handles the other objects. Compared as well:
exceptions (type, message, wrapped exception), partial output before an exception, and warnings
other than deprecations. Not compared: the container types of pdfplumber's object lists, log messages, memory addresses (inline images are named
after one), `RecursionError` messages, decoded data of image streams over 200 kB.

`miner.text` and `markitdown` cover whole documents. The other groups take the first pages and a
few later ones (`*_PAGES` in `apis.py`).

## Oracle

Each group runs three times on the original, in separate processes: as is; on a shuffled heap with
`id()` in `pdfminer.layout` counting down, which shows what depends on addresses; and with that
`id()` in creation order, which is what CONTRACT.md rule 7 asks of the port (`variants.py`). The cache holds digests per page;
`run.py` reruns the original to show a difference.

```
PY tests/parity/oracle.py            # build or resume
PY tests/parity/oracle.py --status   # completeness, failures, unstable groups
PY tests/parity/oracle.py --retry    # redo timeouts and other failures
```

A change to `apis.py`, `canon.py` or `variants.py` changes the oracle version and invalidates the whole cache, so
batch such changes. The cache can be built on Linux: copy `corpus/files`, `corpus/manifest.json`
and `tests/parity`, install the same package versions on Python 3.12.5, set `PARITY_CORPUS`, and
copy `corpus/oracle` back. Then run `run.py --impl original` on the target machine: line widths go
through the C library's `pow`, whose last digit differs between platforms. Delete the oracle files
of documents reported as "the original here differs from the cached oracle" and rebuild them there.

## Corpus

`PY tools/fetch_corpus.py` collects the upstream checkouts, the pdf.js, pdfium, py-pdf and (one
file in five) veraPDF test files, and the documents in `tests/parity/corpus_urls.txt`.
`corpus/manifest.json` lists hash, size and origin. `--only SOURCE` refreshes one source. The files
are untrusted: parse them, never open or execute them otherwise.

## Tests of the harness

`PY -m pytest -p no:cacheprovider tests/parity/test_harness.py` runs it on a fake port
(`tests/parity/fake`) with one deliberate fault at a time.

Upstream tests that fail on the original on this machine too are listed by `upstream_suites.py` and
do not count: they need Ghostscript, Unix line endings or reopening a temporary file.
