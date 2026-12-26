# Compatibility

pdfminer-rs matches pdfminer.six 20260107, pdfplumber 0.11.11 and markitdown 0.1.10. Input the engine
does not reproduce exactly is handed to the original library, which stays installed as a dependency.
`pdfminer_rs.pdfminer.stats()` and `pdfminer_rs.pdfplumber.stats()` count native calls and fallbacks.

## Known differences

- pdfminer's log messages are not emitted.
- pdfminer orders equally distant text boxes by memory address, so its own output can vary between
  runs. pdfminer-rs always uses creation order.
- The position of a stream passed in by the caller can differ after a call.
- Replacing `extract_words` in a subclass does not affect table finding with the `text` strategy.
- Running out of memory inside the engine ends the process instead of raising `MemoryError`.

## Limits

- Peak memory is close to the original's or lower, except for XML export: 1.2 to 1.8 times as much
  on Linux.
- Input handed to the original keeps its flaws. On a damaged page of absurd size, pdfplumber's
  `extract_text(layout=True)` uses all memory, so set a limit when processing untrusted files.
- pdfplumber 0.11.11 no longer installs on Python 3.10.
