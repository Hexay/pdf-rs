"""Inputs for document.py: real files, mutated files and generated documents."""

import random
import re
import zlib

from document_crypt import make_encryption
from paths import UPSTREAM

PASSWORDS = ["", "foo", "usersecret", "ownersecret", "test", "wrong"]
NAMES = [
    b"Type", b"Page", b"Pages", b"Catalog", b"Kids", b"Count", b"MediaBox", b"CropBox", b"Rotate",
    b"Resources", b"Contents", b"Length", b"Filter", b"F", b"DecodeParms", b"DP", b"Predictor",
    b"Root", b"Prev", b"XRefStm", b"Info", b"ID", b"Encrypt", b"Size", b"W", b"Index", b"N",
    b"First", b"ObjStm", b"XRef", b"type", b"Nums", b"Limits", b"PageLabels", b"S", b"P", b"St",
    b"D", b"R", b"r", b"A", b"a", b"LastModified", b"FlateDecode", b"ASCIIHexDecode", b"Fl",
    b"Crypt", b"DCTDecode", b"#ff#fe", b"A#42",
]  # fmt: skip
TOKEN = re.compile(rb"/[A-Za-z0-9]+|\b\d+\b|\b(?:obj|endobj|stream|endstream|xref|trailer|startxref|R)\b")
REPLACEMENTS = [
    b"0", b"1", b"-1", b"5", b"7 0 R", b"99 0 R", b"null", b"true", b"false", b"1.5", b"(str)", b"[]",
    b"<<>>", b"[1 2 3 4]", b"obj", b"endobj", b"stream", b"endstream", b"R", b"xref", b"trailer",
    b"startxref", b"n", b"f", b"", b"2147483648", b"65536", b"\n", b"%",
]  # fmt: skip


def real_files():
    for path in sorted(UPSTREAM.rglob("*.pdf")):
        yield path, path.read_bytes()


def mutate(rng, data):
    data = bytearray(data)
    for _ in range(rng.choice([1, 1, 2, 3, 8])):
        kind = rng.randrange(8)
        at = rng.randrange(len(data) + 1)
        if kind == 0:
            data[at : at + 1] = bytes([rng.randrange(256)])
        elif kind == 1:
            del data[at : at + rng.choice([1, 2, 20, 400])]
        elif kind == 2:
            del data[at:]
        elif kind == 3:
            data[at:at] = data[rng.randrange(len(data) + 1) :][: rng.choice([5, 60, 900])]
        elif kind == 4:
            del data[: rng.choice([1, 7, 100])]
        else:
            tokens = list(TOKEN.finditer(data))
            if tokens:
                # Half of the edits hit the tail, where the xref and trailer live.
                m = rng.choice(tokens[-40:] if kind == 5 else tokens)
                pick = rng.random()
                new = rng.choice(tokens).group() if pick < 0.4 else rng.choice(REPLACEMENTS)
                data[m.start() : m.end()] = b"/" + rng.choice(NAMES) if pick > 0.85 else new
        if not data:
            data = bytearray(b"%PDF")
    return bytes(data)


class Gen:
    """A random document: `objects` maps an id to its body, laid out by `build`."""

    def __init__(self, rng, crypt=None):
        self.rng = rng
        self.crypt = crypt
        self.count = rng.randrange(4, 16)
        self.streams = set()
        self.objects = {}

    def ref(self, objid=None):
        objid = objid or self.rng.randrange(1, self.count + 3)
        return b"%d 0 R" % objid

    def string(self, objid, data=None):
        data = self.rng.choice([b"", b"x", b"D:2020", b"\xfe\xff\x00A\xd8\x00\x00B", b"1.5", b"abc" * 9]) if data is None else data
        if self.crypt and data:
            data = self.crypt.encrypt(self.rng, objid, data)
        return b"<" + data.hex().encode() + b">"

    def value(self, objid, depth=0):
        rng = self.rng
        kind = rng.randrange(10 if depth < 3 else 7)
        if kind == 0:
            return b"%d" % rng.choice([0, 1, -1, 2, 90, 360, -90, 612, 2**31, 2**53 + 1, 2**63 - 1, 3])
        if kind == 1:
            return rng.choice([b"1.5", b"-.25", b"612.0", b"0.1", b"3.", b"100000000000000000000.0"])
        if kind == 2:
            return self.string(objid)
        if kind == 3:
            return b"/" + rng.choice(NAMES)
        if kind == 4:
            return rng.choice([b"true", b"false", b"null", b"foo"])
        if kind in (5, 6):
            return self.ref()
        if kind == 7:
            return self.dict(objid, depth)
        return b"[" + b" ".join(self.value(objid, depth + 1) for _ in range(rng.randrange(6))) + b"]"

    def dict(self, objid, depth=0, **fixed):
        items = {k.encode(): v for k, v in fixed.items() if v is not None}
        for _ in range(self.rng.randrange(3)):
            items.setdefault(self.rng.choice(NAMES), self.value(objid, depth + 1))
        return b"<<" + b" ".join(b"/" + k + b" " + v for k, v in items.items()) + b">>"

    def odd(self, objid, value, chance=0.12):
        """`value`, sometimes behind a reference, wrong or missing."""
        r = self.rng.random()
        if r < chance:
            return self.value(objid)
        if r < 2 * chance:
            target = self.count + 1
            self.count += 1
            self.objects[target] = value
            return self.ref(target)
        return None if r < 2.3 * chance else value

    def box(self, objid):
        rng = self.rng
        n = rng.choice([4, 4, 4, 4, 4, 3, 5, 0])
        items = [rng.choice([b"0", b"612", b"792.5", b"-10", b"1e5", b"true"]) for _ in range(n)]
        if items and rng.random() < 0.15:
            items[rng.randrange(n)] = self.value(objid)
        return b"[" + b" ".join(items) + b"]"

    def stream(self, objid, data, **fixed):
        rng = self.rng
        chain = rng.choice([[], [b"/FlateDecode"], [b"/Fl"], [b"/ASCIIHexDecode"], [b"/AHx", b"/Fl"], [b"/DCTDecode"]])
        if rng.random() < 0.05:
            chain = [self.value(objid)]
        for name in reversed(chain):
            data = zlib.compress(data) if name[1:3] == b"Fl" else data.hex().encode() + b">" if b"H" in name else data
        if self.crypt:
            data = self.crypt.encrypt(rng, objid, data)
        if chain:
            single = len(chain) == 1 and rng.random() < 0.5
            fixed[rng.choice(["Filter", "Filter", "F"])] = self.odd(objid, chain[0] if single else b"[" + b" ".join(chain) + b"]", 0.05)
        if rng.random() < 0.1:
            fixed["DecodeParms"] = self.value(objid)
        length = self.odd(objid, b"%d" % len(data), 0.07)
        self.streams.add(objid)
        eol = rng.choice([b"\n", b"\n", b"\r\n", b" \n"])
        return self.dict(objid, Length=length, **fixed) + b"\nstream" + eol + data + b"\nendstream"

    def label_tree(self, objid, depth=0):
        rng = self.rng
        nums = []
        for _ in range(rng.randrange(4)):
            style = rng.choice([None, b"/D", b"/R", b"/r", b"/A", b"/a", b"/X"])
            start = rng.choice([None, b"%d" % rng.choice([1, 3, 0, 26, 27, 52, 700, 3999, 3888, 9])])
            prefix = rng.choice([None, self.string(objid)])
            nums.append(b"%d " % rng.randrange(6) + (self.odd(objid, self.dict(objid, 9, S=style, St=start, P=prefix), 0.05) or b"null"))
        kids = None
        if depth < 2 and rng.random() < 0.4:
            kids = b"[" + b" ".join(self.label_tree(objid, depth + 1) for _ in range(2)) + b"]"
        return self.dict(objid, 9, Nums=self.odd(objid, b"[" + b" ".join(nums) + b"]", 0.05), Kids=kids)

    def fill(self):
        rng = self.rng
        pages = [i for i in range(3, self.count + 1) if rng.random() < 0.6]
        base = self.count
        for objid in range(3, base + 1):
            if objid in pages:
                self.objects[objid] = self.dict(
                    objid,
                    Type=self.odd(objid, b"/Page", 0.04),
                    MediaBox=self.odd(objid, self.box(objid)),
                    CropBox=rng.choice([None, self.box(objid)]),
                    Rotate=rng.choice([None, b"90", b"-90", b"450", self.value(objid)]),
                    Contents=rng.choice([self.ref(), b"[" + self.ref() + b" " + self.ref() + b"]", None]),
                    Resources=self.odd(objid, self.dict(objid)),
                )
            elif rng.random() < 0.6:
                self.objects[objid] = self.stream(objid, rng.randbytes(rng.choice([0, 5, 40, 300])))
            else:
                self.objects[objid] = self.value(objid)
        kids = [self.ref(p) for p in pages]
        if rng.random() < 0.3:
            kids.insert(0, rng.choice([b"%d" % rng.randrange(1, self.count + 2), self.ref(2), self.value(2)]))
        if len(kids) > 2 and rng.random() < 0.5:
            node = self.count + 1
            self.count += 1
            self.objects[node] = self.dict(node, Type=b"/Pages", Kids=b"[" + b" ".join(kids[1:]) + b"]", Rotate=b"180", MediaBox=self.box(node))
            kids = [kids[0], self.ref(node)]
        self.objects[2] = self.dict(2, Type=self.odd(2, b"/Pages", 0.03), Kids=self.odd(2, b"[" + b" ".join(kids) + b"]", 0.04), MediaBox=rng.choice([None, self.box(2)]))
        labels = self.label_tree(1) if rng.random() < 0.5 else None
        self.objects[1] = self.dict(1, Type=b"/Catalog", Pages=self.odd(1, self.ref(2), 0.03), PageLabels=self.odd(1, labels, 0.05) if labels else None, CropBox=rng.choice([None, self.box(1)]))

    def build(self):
        rng = self.rng
        self.fill()
        out = bytearray(b"%PDF-1.7\n")
        offsets, inner = {}, {}
        packed = [i for i in self.objects if i not in self.streams and rng.random() < 0.7]
        style = rng.choice(["table", "stream", "hybrid", "none"])
        objects = dict(self.objects)
        if style != "table" and packed and rng.random() < 0.8:
            holder = self.count + 1
            self.count += 1
            header, body = [], b""
            for i in packed:
                header.append(b"%d %d" % (i, len(body)))
                body += objects.pop(i) + b" "
            data = b" ".join(header) + b"\n" + body
            if self.crypt:  # Strings inside object streams are not encrypted on their own.
                data = re.sub(rb"<[0-9a-f]+>", lambda _: b"<41>", data)
            count = rng.choice([len(packed)] * 6 + [0, -1, len(packed) + 3, 1])
            objects[holder] = self.stream(holder, data, Type=b"/ObjStm", N=b"%d" % count, First=b"%d" % 9)
            inner = {i: (holder, n) for n, i in enumerate(packed)}
        order = list(objects)
        rng.shuffle(order)
        for i in order:
            offsets[i] = len(out) + (rng.choice([0, 0, 1, -3, 30]) if rng.random() < 0.05 else 0)
            head = i if rng.random() > 0.02 else i + 1
            out += b"%d %d obj\n" % (head, rng.choice([0] * 20 + [1])) + objects[i] + b"\nendobj" + rng.choice([b"\n", b"\r\n", b" "])
            if out[-1:] == b" " and style == "none":
                out += b"\n"
        extra = dict(Root=self.odd(1, self.ref(1), 0.02), Info=rng.choice([None, self.ref(), self.dict(1, 9)]))
        if self.crypt:
            extra.update(self.crypt.trailer(rng, out, offsets, self.count + 7))
        size = b"%d" % (self.count + 9)
        if style == "none":
            out += b"trailer\n" + self.dict(0, 9, **extra) + rng.choice([b"\n", b"", b"\nstartxref\n0\n%%EOF"])
            return bytes(out)
        stream_at = None
        if style in ("stream", "hybrid"):
            stream_at = len(out)
            out += self.xref_stream(offsets, inner, size, extra if style == "stream" else {})
        start = stream_at
        if style in ("table", "hybrid"):
            first = len(out)
            out += self.xref_table(offsets, extra | {"Size": size, "XRefStm": b"%d" % stream_at if stream_at else None})
            start = first
            if rng.random() < 0.3:
                prev = b"%d" % rng.choice([first, first, stream_at or 0])
                start = len(out)
                out += self.xref_table(dict(list(offsets.items())[:3]), extra | {"Prev": prev})
        if rng.random() < 0.03:
            start += rng.choice([1, -1, 100000])
        out += b"startxref" + rng.choice([b"\n", b"\r\n", b"\n\n"]) + b"%d\n%%%%EOF" % start + rng.choice([b"\n", b"", b"\n" * 5000])
        return bytes(out)

    def xref_table(self, offsets, trailer):
        rng = self.rng
        eol = rng.choice([b" \n", b"\r\n", b"\n"])
        out = b"xref\n0 1\n0000000000 65535 f" + eol
        ids = sorted(offsets, reverse=rng.random() < 0.1)
        while ids:
            run = [ids.pop(0)]
            while ids and ids[0] == run[-1] + 1:
                run.append(ids.pop(0))
            out += b"%d %d\n" % (run[0], len(run))
            for i in run:
                out += b"%010d %05d n" % (offsets[i], 0) + eol
        return out + b"trailer\n" + self.dict(0, 9, **trailer) + b"\n"

    def xref_stream(self, offsets, inner, size, trailer):
        rng = self.rng
        w = rng.choice([(1, 3, 1), (1, 2, 2), (1, 4, 0), (0, 3, 1), (2, 8, 1)])
        rows = {i: (1, at, 0) for i, at in offsets.items()} | {i: (2, *loc) for i, loc in inner.items()}
        ids = sorted(rows)
        full = rng.random() < 0.4
        if full:
            ids = range(ids[-1] + 1)
        data = b"".join((v % 256**n).to_bytes(n, "big") for i in ids for v, n in zip(rows.get(i, (0, 0, 0)), w))
        index = None if full else b"[" + b" ".join(b"%d 1" % i for i in ids) + b"]"
        size = b"%d" % len(ids) if full else size
        packed = zlib.compress(data)
        widths = b"[%d %d %d]" % w
        head = self.dict(0, 9, Type=b"/XRef", Size=size, W=widths, Index=index, Filter=b"/FlateDecode", Length=b"%d" % len(packed), **trailer)
        return b"%d 0 obj\n" % (self.count + 5) + head + b"\nstream\n" + packed + b"\nendstream\nendobj\n"


def generated(seed):
    rng = random.Random(seed)
    if rng.random() < 0.4:
        crypt, password = make_encryption(rng)
        return password, Gen(rng, crypt).build()
    return "", Gen(rng).build()
