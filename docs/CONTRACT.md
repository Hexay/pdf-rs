# pdfminer-rs contract

Bit-exact, faster replacements for pdfminer.six **20260107** and pdfplumber **0.11.11**, plus a
markitdown **0.1.10** adapter. Reference interpreter: CPython 3.12. [PARITY.md](PARITY.md) covers
setup and testing.

## Rules

1. **The original's behaviour is the spec, bugs included.** Port from its source, never from the PDF
   specification or from memory.
2. **Never guess.** Input we do not reproduce exactly returns `PdfError::Unsupported`; where the
   original raises, return `PdfError::Raises`. The Python layer then reruns the original library, so
   output and exceptions still match. Fallback is a safety net, not a way to skip work: the parity
   harness reports the fallback rate and it must stay low.
3. **No panics on any input.** Check indexing and arithmetic; bound recursion and allocation.
4. **Numbers are `Num`** (f64 plus an int flag) wherever the value can reach Python output. Keep the
   original's operand order and association; never use `mul_add` or reorder sums. `min`/`max` keep
   the first argument on ties. True division checks for zero first (`Raises("ZeroDivisionError")`).
5. **Python semantics come from `pycompat`**: whitespace, `repr`, `round`, `sum`, `float()`.
   Sorting must be stable and by the same key. Dict and set iteration order matters: check whether
   the original iterates a dict (insertion order) or a set (hash order; return `Unsupported` if the
   order can reach the output and cannot be reproduced).
6. `settings.STRICT` is False. Log messages are not reproduced; warnings raised through `warnings`
   are (return `Unsupported` for that input if needed).
7. **Ties by `id()`** in `group_textboxes`: the original orders equal-distance pairs by memory
   address. Break ties by creation order. The harness records files where the original disagrees
   with itself.
8. Files stay under 300 lines (generated tables excepted); split by responsibility. Comments only
   for gotchas. No `unsafe` without a measured reason.

## Layers

| Crate | Ports | Depends on |
|---|---|---|
| pdf-core | psparser, pdfparser, pdfdocument, pdfpage, filters, cmapdb, pdffont, pdfinterp, render_string | - |
| pdf-layout | layout.py, PDFLayoutAnalyzer, Text/HTML/XML/HOCR converters | pdf-core |
| pdf-plumber | process_object for chars, clustering, words, textmap, dedupe, tables | pdf-layout |
| pdf-py | PyO3 module `pdfminer_rs._native` (abi3, 3.10+) | all |

Python packages in `python/pdfminer_rs/`:

- `pdfminer_rs.pdfminer`: `extract_text`, `extract_pages`, `extract_text_to_fp` with the original's
  signatures. `extract_pages` yields real `pdfminer.layout` objects.
- `pdfminer_rs.pdfplumber`: `open`, `PDF`, `Page`: subclasses of pdfplumber's own classes that override
  only the compute-heavy members. Display, CLI, repair, annotations and structure are inherited.
- `pdfminer_rs.markitdown`: adapter that runs markitdown's PDF converter on the native engine, honouring
  its per-page and per-document limits.

pdfminer.six and pdfplumber stay installed as dependencies: they supply the public classes and the
fallback.
