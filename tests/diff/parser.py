"""Differential test of pdf_core::parser against pdfminer's own parsers.

Usage: python tests/diff/parser.py <diff_parser binary> <pdf root> [random cases] [seed]

Runs the original on the same inputs as crates/pdf-core/examples/diff_parser.rs and compares the
dumps: values, int versus float, float bits, positions and exception class. Where Rust answers
Unsupported, its output up to there must still match and the reason must fit the input.
"""

import collections
import hashlib
import io
import logging
import multiprocessing
import os
import re
import subprocess
import sys
import tempfile
import warnings
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import parser_cases
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfexceptions import PDFKeyError, PDFObjectNotFound, PDFTypeError
from pdfminer.pdfinterp import PDFContentParser
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser, PDFStreamParser
from pdfminer.pdftypes import PDFObjRef, PDFStream, stream_value
from pdfminer.psparser import PSEOF, PSKeyword, PSLiteral, PSStackParser

logging.disable(logging.CRITICAL)
MAX_REAL_STREAM = 200_000

# Reason -> whether the input can have caused it.
UNSUPPORTED = {
    "int beyond i64": re.compile(rb"[\d_]{19}").search,
    "int literal over the digit limit": re.compile(rb"\d{4301}").search,
    "stream length far beyond the file": re.compile(rb"\d{10}").search,
    "indirect stream dictionary": re.compile(rb"R[^R]*stream").search,
    "deeply nested object": lambda data: len(re.findall(rb"[\[{]|<<", data)) > 256,
    "huge non-name dict key": lambda data: data.count(b"<<") > 12,
}


class FakeDoc:
    def __init__(self, encrypted):
        self.decipher = "decipher" if encrypted else None

    def getobj(self, objid):
        kind = objid % 7
        if kind == 0:
            raise PDFObjectNotFound(objid)
        if kind == 1:
            return b"12"
        if kind == 2:
            raise PDFKeyError("x")
        if kind == 3:
            raise PDFTypeError("x")
        return objid


def dump_dict(d):
    return "{" + "".join(f"{k.encode().hex()}:{dump(v)}," for k, v in d.items()) + "}"


def dump(o):
    if o is None:
        return "N"
    if isinstance(o, bool):
        return "T" if o else "F"
    if isinstance(o, int):
        return f"i{o}"
    if isinstance(o, float):
        return "f" + parser_cases.float_bits(o)
    if isinstance(o, bytes):
        return "s" + o.hex()
    if isinstance(o, PSLiteral):
        return "n" + o.name.encode().hex() if isinstance(o.name, str) else "b" + o.name.hex()
    if isinstance(o, PSKeyword):
        return "k" + o.name.hex()
    if isinstance(o, PDFObjRef):
        return f"R{o.objid}"
    if isinstance(o, list):
        return "[" + "".join(dump(v) + "," for v in o) + "]"
    if isinstance(o, dict):
        return dump_dict(o)
    if isinstance(o, PDFStream):
        return "S" + ("e" if o.decipher else "") + dump_dict(o.attrs) + o.rawdata.hex()
    raise TypeError(type(o))


def entry(pair):
    return f"@{pair[0]}{dump(pair[1])} "


def run_content(out, streams):
    try:
        parser = PDFContentParser([PDFStream({}, s) for s in streams])
        while True:
            out.append(dump(parser.nextobject()[1]) + " ")
    except PSEOF:
        out.append("EOF ")


def run_ops(out, flags, start, ops, data):
    parser = PDFStreamParser(data) if flags[1] == "1" else PDFParser(io.BytesIO(data))
    parser.fallback = flags[0] == "1"
    parser.set_document(FakeDoc(flags[2] == "1"))
    parser.seek(start)
    calls = {
        "t": lambda: entry(parser.nexttoken()),
        "l": lambda: "@{}l{} ".format(*(lambda p, s: (p, s.hex()))(*parser.nextline())),
        "o": lambda: entry(parser.nextobject()),
    }
    for op in ops:
        if op[0] == "s":
            parser.seek(int(op[1:]))
        elif op[0] == "p":
            out.extend(map(entry, parser.pop(int(op[1:]))))
            out.append("; ")
        else:
            call = calls[op.lower()]
            try:
                out.append(call())
                while op.isupper():
                    out.append(call())
            except PSEOF:
                out.append("EOF ")


class LoggingStack(PSStackParser):
    def do_keyword(self, pos, token):
        self.out.append(dump(token) + " ")
        kind = len(token.name) % 4
        if kind == 0:
            self.out.extend(map(entry, self.popall()))
        elif kind == 1:
            self.out.extend(map(entry, self.pop(2)))
        elif kind == 2:
            for _, obj in self.pop(1):
                self.out.append(f"r{str(obj).encode().hex()} ")
        else:
            self.push((pos, token))


def run_stack(out, data):
    parser = LoggingStack(io.BytesIO(data))
    parser.out = out
    try:
        parser.nextobject()
    except PSEOF:
        out.append("EOF ")
        out.extend(map(entry, parser.popall()))


def run_rev(out, data):
    out.extend(f"l{line.hex()} " for line in PDFParser(io.BytesIO(data)).revreadlines())


RUN = {"content": run_content, "ops": run_ops, "stack": run_stack, "rev": run_rev}


def expected(case):
    out = []
    try:
        RUN[case[0]](out, *case[1:])
    except Exception as e:
        out.append("!" + type(e).__name__)
    return "".join(out)


def encode(case, previous):
    if case[0] == "content":
        return "content\t" + (",".join(s.hex() for s in case[1]) or "-" * (not case[1]))
    data = "=" if case[-1] is previous else case[-1].hex()
    if case[0] == "ops":
        return f"ops\t{case[1]}\t{case[2]}\t{','.join(case[3])}\t{data}"
    return f"{case[0]}\t{data}"


def judge(case, want, got):
    if want == got:
        return "equal, raises" if "!" in want else "equal"
    if "?" in got:
        prefix, reason = got.split("?")
        data = b"".join(case[1]) if case[0] == "content" else case[-1]
        if want.startswith(prefix) and UNSUPPORTED[reason](data):
            return f"unsupported: {reason}"
    return "DIFFERENT"


def compare(binary, label, cases):
    """Counter of (mode, verdict), and descriptions of the first differences."""
    counts, bad = collections.Counter(), []
    fd, path = tempfile.mkstemp(suffix=".cases")
    try:
        with os.fdopen(fd, "w", newline="\n") as f:
            previous = None
            for case in cases:
                f.write(encode(case, previous) + "\n")
                previous = None if case[0] == "content" else case[-1]
        # A file, because single writes of many megabytes to a pipe can fail on Windows.
        with tempfile.TemporaryFile("w+") as out:
            run = subprocess.run([binary, path], stdout=out, stderr=subprocess.PIPE, text=True)
            out.seek(0)
            lines = out.read().splitlines()
    finally:
        os.unlink(path)
    if run.returncode or len(lines) != len(cases):
        case = cases[min(len(lines), len(cases) - 1)]
        return counts, [(label, "CRASH", run.stderr[-500:], repr(case)[:3000], "")]
    for case, got in zip(cases, lines):
        want = expected(case)
        verdict = judge(case, want, got)
        counts[case[0], verdict] += 1
        if verdict == "DIFFERENT" and len(bad) < 3:
            at = len(os.path.commonprefix([want, got]))
            bad.append((label, at, want[max(0, at - 80) :][:160], got[max(0, at - 80) :][:160], repr(case)[:3000]))
    return counts, bad


def pdf_cases(path):
    """The whole file through every file-level mode, and each decoded stream."""
    data = Path(path).read_bytes()
    cases = [("rev", data), ("ops", "000", 0, ["L"], data), ("ops", "000", 0, ["T"], data)]
    cases += [("ops", flags, 0, ["O"], data) for flags in ("001", "100", "010")]
    for m in re.finditer(rb"\d+\s+\d+\s+obj\b", data):
        cases += [("ops", f, m.start(), ["t", "t", "t", "o", "t", "l"], data) for f in ("000", "100")]
    cases += [("ops", "000", m.start(), ["t", "o", "p1"], data) for m in re.finditer(rb"trailer", data)]
    try:
        cases += decoded_cases(io.BytesIO(data))
    except Exception:
        pass
    return cases


def decoded_cases(fp):
    cases = []
    doc = PDFDocument(PDFParser(fp))
    for objid in {i for xref in doc.xrefs for i in xref.get_objids()}:
        try:
            obj = doc.getobj(objid)
            decoded = obj.get_data() if isinstance(obj, PDFStream) else b""
        except Exception:
            continue
        if not 0 < len(decoded) <= MAX_REAL_STREAM:
            continue
        cases.append(("content", [decoded]))
        cases.append(("stack", decoded))
        if str(obj.get("Type")) == "/'ObjStm'":
            cases.append(("ops", "010", 0, ["O"], decoded))
    for page in PDFPage.create_pages(doc):
        cases.append(("content", [stream_value(c).get_data() for c in page.contents]))
    return cases


def job(args):
    warnings.simplefilter("ignore")
    kind, binary, arg = args
    if kind == "pdf":
        label, cases = arg, pdf_cases(arg)
    else:
        seed, count, samples = arg
        label, cases = f"seed {seed}", parser_cases.random_cases(seed, count, samples)
    return (kind, *compare(binary, label, cases))


def unique_pdfs(root):
    seen = {}
    for path in sorted(Path(root).rglob("*.pdf")):
        seen.setdefault(hashlib.sha256(path.read_bytes()).digest(), str(path))
    return list(seen.values())


def main():
    binary, root = sys.argv[1:3]
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 100_000
    seed = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    pdfs, chunk = unique_pdfs(root), 1000
    jobs = [("pdf", binary, p) for p in pdfs]
    jobs += [("random", binary, (seed + i, chunk, pdfs)) for i in range(count // chunk)]
    totals, bad = collections.Counter(), []
    with multiprocessing.Pool(8) as pool:
        for kind, counts, differences in pool.imap_unordered(job, jobs):
            totals.update({(kind, *key): n for key, n in counts.items()})
            bad += differences
    print(f"{len(pdfs)} distinct PDFs, seeds {seed}..{seed + count // chunk - 1}")
    for key, n in sorted(totals.items()):
        print(f"{n:9}  {' / '.join(key)}")
    for difference in bad[:6]:
        print("----", *difference, sep="\n")
    print("FAILED" if bad else "OK", len(bad))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
