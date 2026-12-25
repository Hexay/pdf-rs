"""Differential test of pdf_core::document against pdfminer.six.

    cargo build --release -p pdf-core --example diff_document
    .venv/Scripts/python.exe tests/diff/document.py [--exe PATH] [--mutated N] [--generated N] [--seed N]

Each case is opened by both sides; every field of the dumps must match. A field where Rust answers
Unsupported is counted per reason, not compared.
"""

import argparse
import collections
import logging
import random
import struct
import subprocess
from concurrent.futures import ProcessPoolExecutor
from hashlib import md5
from io import BytesIO
from itertools import islice, zip_longest
from pathlib import Path

import document_cases as cases
from document_edge import edge_cases
from paths import example
from pdfminer import pdftypes
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfexceptions import PDFObjectNotFound
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser
from pdfminer.pdftypes import PDFObjRef, PDFStream, resolve1, resolve_all
from pdfminer.psparser import PSKeyword, PSLiteral
from pdfminer.utils import decode_text

EXE = example("document")
MAX_OBJECTS = 3000
MAX_RESOLVED = 40
CYCLE = "?deeply nested or cyclic object"


logging.disable()


class Hang(BaseException):
    """The original loops for ever or for far too long."""


calls = 0
real_getobj, real_init = PDFDocument.getobj, PDFStream.__init__


def counted_getobj(self, objid):
    global calls
    calls += 1
    if calls > 400_000:
        raise Hang
    return real_getobj(self, objid)


def keep_raw(self, attrs, rawdata, decipher=None):
    real_init(self, attrs, rawdata, decipher)
    self.raw = rawdata  # decode() drops rawdata


PDFDocument.getobj, PDFStream.__init__ = counted_getobj, keep_raw


def real(v):
    return struct.pack(">d", v).hex()


def digest(data):
    return f"{len(data)}:{md5(data).hexdigest()}"


def dump(o):
    if o is None:
        return "n"
    if isinstance(o, bool):
        return f"b{o:d}"
    if isinstance(o, int):
        return f"i{o}"
    if isinstance(o, float):
        return "r" + real(o)
    if isinstance(o, bytes):
        return "s" + o.hex()
    if isinstance(o, PSLiteral):
        return "/" + o.name.encode().hex() if isinstance(o.name, str) else "/b" + o.name.hex()
    if isinstance(o, PSKeyword):
        return "k" + o.name.hex()
    if isinstance(o, list):
        return "[" + ",".join(map(dump, o)) + "]"
    if isinstance(o, dict):
        return "{" + ",".join(f"{k.encode().hex()}:{dump(v)}" for k, v in o.items()) + "}"
    if isinstance(o, PDFStream):
        return f"S({o.objid},{o.genno or 0},{dump(o.attrs)},{digest(o.raw)})"
    assert isinstance(o, PDFObjRef), type(o)
    return f"R{o.objid}"


def field(f):
    try:
        return f()
    except Exception as e:
        return "!struct.error" if isinstance(e, struct.error) else f"!{type(e).__name__}"


def dump_page(p):
    rect = lambda r: ",".join(f"{isinstance(v, int):d}{real(v)}" for v in r)
    label = "None" if p.label is None else f'Some("{p.label.encode().hex()}")'
    contents = ",".join(field(lambda: dump(resolve1(c))) for c in p.contents)
    return (
        f"page {p.pageid:d} {dump(p.attrs)} {label} {dump(p.resources)} [{rect(p.mediabox)}] "
        f"[{rect(p.cropbox)}] {contents} {p.rotate}"
    )


def helpers(obj):
    elements = list(obj.values())[:8] if isinstance(obj, dict) else obj[:8] if isinstance(obj, list) else [obj]
    out = ""
    for o in elements:
        num = pdftypes.num_value(o)
        out += (
            f"{pdftypes.int_value(o):d},{real(pdftypes.float_value(o))},{isinstance(num, int):d}{real(num)},"
            f"{pdftypes.str_value(o).hex()},{len(pdftypes.list_value(o))},{len(pdftypes.dict_value(o))},"
            f"{len(pdftypes.stream_value(o).raw)}/"
        )
    return out


def objid_lists(doc):
    out = []
    for xref in doc.xrefs:
        ids = list(islice(xref.get_objids(), 1_000_000))
        if len(ids) == 1_000_000:
            raise Hang
        out.append(ids)
    return out


def dump_document(data, password):
    opened = lambda: PDFDocument(PDFParser(BytesIO(data)), password)
    try:
        doc = opened()
    except Exception:
        return [field(opened)]
    fields = [f"extractable={doc.is_extractable:d}", "catalog=" + dump(doc.catalog)]
    fields += ["info=" + dump(d) for d in doc.info]
    fields += ["trailer=" + dump(x.get_trailer()) for x in doc.xrefs]
    fields.append(field(lambda: "|".join(map(dump_page, PDFPage.create_pages(doc)))))
    lists = []
    fields.append(field(lambda: lists.extend(objid_lists(doc)) or show_lists(lists)))
    ids = [i for ids in lists for i in ids][:MAX_OBJECTS] + [0, -1, 7, 99999]
    for i in ids:
        obj = None

        def get():
            nonlocal obj
            obj = PDFObjRef(doc, i).resolve()
            return dump(obj)

        fields.append(f"{i}=" + field(get))
        if fields[-1].startswith(f"{i}=!"):
            continue
        fields.append(field(lambda: helpers(obj)))
        if isinstance(obj, PDFStream):
            fields.append(field(lambda: digest(obj.get_data())))
    # resolve_all rewrites cached dicts in place, so it runs last and on its own document.
    doc = opened()
    for i in ids[:MAX_RESOLVED]:
        fields.append(field(lambda: digest(dump(resolve_all(PDFObjRef(doc, i))).encode())))
    return fields


def show_lists(lists):
    return "[" + ",".join(f"{len(x)}:" + ",".join(map(str, x[:MAX_OBJECTS])) for x in lists) + "]"


def reference(case):
    global calls
    calls = 0
    password, data = case
    if password is None:
        return [decode_text(data).encode().hex()]
    try:
        return dump_document(data, password)
    except Hang:
        return ["hang"]


def make_case(spec):
    kind, arg, seed = spec
    if kind == "file":
        return seed, Path(arg).read_bytes()
    if kind == "edge":
        return "", next(islice(edge_cases(), seed, None))
    if kind == "text":
        rng = random.Random(seed)
        prefix = rng.choice([b"", b"\xfe\xff"])
        return None, prefix + bytes(rng.choice([rng.randrange(256), 0, 0xD8, 0xDC, 0x41]) for _ in range(rng.randrange(20)))
    if kind == "generated":
        return cases.generated(seed)
    rng = random.Random(seed)
    if kind == "mutated":
        password, data = arg[1], Path(arg[0]).read_bytes()
    else:
        password, data = cases.generated(seed // 5)
    return password, cases.mutate(rng, data)


def compare(ref, got):
    """(status, detail): match, fallback, hang or DIFF."""
    if ref == ["hang"]:
        return "hang", ""
    # Rust stops a cyclic resolve_all early; the original overflows its stack.
    got = [r if r == "!RecursionError" and g == CYCLE else g for r, g in zip_longest(ref, got) if g is not None]
    reasons = [g.split("?", 1)[1] for g in got if "?" in g]
    for r, g in zip(ref, got):
        if r != g and "?" not in g:
            if r[:1] == g[:1] == "!":
                return "raises, other class", (r, g)
            return "DIFF", f"\n   python {r[:600]}\n   rust   {g[:600]}"
    if len(ref) != len(got) and not reasons:
        return "DIFF", f"field count {len(ref)} {len(got)}"
    if reasons:
        return "fallback", (reasons[0], ref[0].startswith("!") or any(r.startswith("!") for r, g in zip(ref, got) if "?" in g))
    return "match", ref[0] if len(ref) == 1 and ref[0].startswith("!") else "opened"


def run_chunk(job):
    exe, specs = job
    inputs = [make_case(s) for s in specs]
    head = lambda p: "text:" if p is None else p.encode().hex()
    text = "".join(f"{head(p)} {d.hex()}\n" for p, d in inputs)
    done = subprocess.run([exe], input=text, capture_output=True, text=True, timeout=500)
    lines = done.stdout.splitlines()
    out = []
    for n, (spec, case) in enumerate(zip(specs, inputs)):
        if n >= len(lines):
            out.append((spec, "DIFF", f"rust died: exit {done.returncode} {done.stderr[-400:]}"))
            break
        out.append((spec, *compare(reference(case), lines[n].split(";"))))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(EXE))
    ap.add_argument("--mutated", type=int, default=6000)
    ap.add_argument("--generated", type=int, default=8000)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--jobs", type=int, default=8)
    args = ap.parse_args()

    files = [str(p) for p, _ in cases.real_files()]
    small = [f for f in files if Path(f).stat().st_size < 40_000]
    rng = random.Random(args.seed)
    base = args.seed * 10_000_000
    specs = [("file", f, p) for f in files for p in (cases.PASSWORDS if "encr" in f or "pass" in f else [""])]
    chunks = [[s] for s in specs]
    chunks += [[("edge", None, i)] for i, _ in enumerate(edge_cases())]
    fuzz = [("text", None, base + i) for i in range(2000)]
    fuzz += [("generated", None, base + i) for i in range(args.generated)]
    fuzz += [("regenerated", None, base + i) for i in range(args.generated)]
    fuzz += [("mutated", (rng.choice(small), rng.choice(["", "foo", "usersecret"])), base + i) for i in range(args.mutated)]
    chunks += [fuzz[i : i + 50] for i in range(0, len(fuzz), 50)]

    tally = collections.defaultdict(collections.Counter)
    detail = collections.Counter()
    shown = 0
    with ProcessPoolExecutor(args.jobs) as pool:
        for result in pool.map(run_chunk, [(args.exe, c) for c in chunks]):
            for spec, status, info in result:
                tally[spec[0]][status] += 1
                if status == "DIFF":
                    shown += 1
                    if shown <= 12:
                        print("DIFF", spec, info)
                else:
                    detail[(status, info)] += 1
                    if status == "fallback" and spec[0] in ("file", "edge"):
                        print("fallback", spec, info)
    for kind, counts in tally.items():
        print(kind, dict(counts))
    print(f"documents compared: {sum(map(sum, (c.values() for c in tally.values())))}")
    for (status, info), n in detail.most_common(40):
        print(f"  {n:6} {status} {info}")
    return 1 if shown else 0


if __name__ == "__main__":
    raise SystemExit(main())
