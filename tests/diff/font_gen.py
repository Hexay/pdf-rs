"""Seeded PDFs full of plausible and malformed font dictionaries, for font.py."""

import random
import struct
import zlib


class Name:
    def __init__(self, raw):
        self.raw = raw.encode() if isinstance(raw, str) else raw


class Ref:
    def __init__(self, objid):
        self.objid = objid


class Stream:
    def __init__(self, attrs, data):
        self.attrs, self.data = attrs, data


def dump(o):
    if o is None:
        return b"null"
    if isinstance(o, bool):
        return b"true" if o else b"false"
    if isinstance(o, (int, float)):
        return (f"{o:.10f}" if isinstance(o, float) else str(o)).encode()
    if isinstance(o, bytes):
        return b"<" + o.hex().encode() + b">"
    if isinstance(o, Name):
        plain = b"-_.,+"
        safe = (bytes([c]) if bytes([c]).isalnum() or c in plain else b"#%02x" % c for c in o.raw)
        return b"/" + b"".join(safe)
    if isinstance(o, Ref):
        return b"%d 0 R" % o.objid
    if isinstance(o, list):
        return b"[" + b" ".join(map(dump, o)) + b"]"
    if isinstance(o, dict):
        return b"<<" + b" ".join(dump(Name(k)) + b" " + dump(v) for k, v in o.items()) + b">>"
    attrs = {**o.attrs, "Length": len(o.data)}
    return dump(attrs) + b"\nstream\n" + o.data + b"\nendstream"


class Pdf:
    def __init__(self):
        self.objects = [{"Type": Name("Catalog"), "Pages": Ref(2)},
                        {"Type": Name("Pages"), "Kids": [], "Count": 0}]

    def add(self, o):
        self.objects.append(o)
        return Ref(len(self.objects))

    def build(self):
        out, offsets = bytearray(b"%PDF-1.4\n"), []
        for i, o in enumerate(self.objects, 1):
            offsets.append(len(out))
            out += b"%d 0 obj\n" % i + dump(o) + b"\nendobj\n"
        start = len(out)
        out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(offsets) + 1)
        out += b"".join(b"%010d 00000 n \n" % o for o in offsets)
        out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (
            len(offsets) + 1, start)
        return bytes(out)


GLYPHS = ["A", "space", "f_i", "ffi", "uni0041", "uni00410042", "u1F600", "u110000", "uniD800",
          "uni12G4", "breve", "ubreve", "union", "g12", ".notdef", "a.alt", "nbspace", "Euro",
          "uni", "u", "a_uni0062.sc", "cid_12", "one", "", b"\xff\xfe", "eacute", "u0 12"]
STANDARD = ["Helvetica", "Times-Roman", "Symbol", "ZapfDingbats", "Arial,Bold", "CourierNew",
            "TimesNewRoman,Italic", "Courier-Oblique"]
CMAPS = ["Identity-H", "Identity-V", "DLIdent-H", "DLIdent-V", "OneByteIdentityH",
         "OneByteIdentityV", "UniJIS-UCS2-H", "UniJIS-UCS2-V", "90ms-RKSJ-H", "UniGB-UCS2-H",
         "ETen-B5-H", "KSCms-UHC-V", "GBK-EUC-V", "H", "V", "Bogus"]
ENCODINGS = ["StandardEncoding", "MacRomanEncoding", "WinAnsiEncoding", "PDFDocEncoding",
             "Identity-H", "Custom"]


class FontGen:
    """`junk` is the chance that any one value is replaced by something of the wrong kind."""

    def __init__(self, seed, font_files, type1_files):
        self.r = random.Random(seed)
        self.font_files, self.type1_files = font_files, type1_files
        self.pdf = Pdf()
        self.fonts = []

    def junk_value(self, depth=0):
        r = self.r
        simple = [None, True, False, 0, 1, -3, 7.0, 0.5, -250.25, b"", b"12", b" 1e2 ", b"nan",
                  b"1_0", b"ab", b"Identity", b"abcd", Name("Identity-H"), Name("Foo"),
                  Name(b"\xff"), Ref(9999), [], {}, 70000, 2**40]
        k = r.randrange(len(simple) + 4)
        if k < len(simple):
            return simple[k]
        if k == len(simple) or depth > 1:
            return self.pdf.add(r.choice([5, 250.5, b"3", None, Name("Bar"), [1, 2, 3, 4]]))
        if k == len(simple) + 1:
            return [self.junk_value(depth + 1) for _ in range(r.randrange(7))]
        if k == len(simple) + 2:
            return {c: self.junk_value(depth + 1) for c in ["A", "Identity", "1", "CMapName"]}
        return self.pdf.add(Stream({"CMapName": Name("Identity-H")}, b"x"))

    def v(self, value):
        """Sometimes junk, sometimes behind a reference."""
        x = self.r.random()
        if x < self.junk:
            return self.junk_value()
        return self.pdf.add(value) if x < self.junk + 0.15 else value

    def num(self, lo=-300, hi=1200):
        x = self.r.randint(lo, hi)
        return x if self.r.random() < 0.7 else self.r.choice([x + 0.125, float(x), x / 7])

    def nums(self, n, *bounds):
        return [self.v(self.num(*bounds)) for _ in range(n)]

    def stream(self, data, **attrs):
        k = self.r.random()
        if k < 0.5:
            return self.pdf.add(Stream({"Filter": Name("FlateDecode"), **attrs}, zlib.compress(data)))
        if k < 0.6:
            attrs = {"Filter": [Name("AHx"), Name("Fl")], **attrs}
            return self.pdf.add(Stream(attrs, zlib.compress(data).hex().encode() + b">"))
        if k < 0.6 + self.junk / 2:
            return self.pdf.add(Stream({"Filter": Name("Bogus"), **attrs}, data))
        if k < 0.6 + self.junk:
            attrs = {"Filter": Name("Fl"), "DecodeParms": {"Predictor": 5}, **attrs}
            return self.pdf.add(Stream(attrs, zlib.compress(data)))
        return self.pdf.add(Stream(attrs, data))

    def mutate(self, data):
        r, data = self.r, bytearray(data)
        for _ in range(r.randrange(1, 6)):
            if data:
                at = r.randrange(len(data))
                data[at] = r.randrange(256)
        return bytes(data[: r.randrange(len(data) + 1)] if r.random() < 0.3 else data)

    def descriptor(self):
        r, d = self.r, {"Type": Name("FontDescriptor")}
        if r.random() < 0.95:
            d["FontName"] = self.v(r.choice([Name("ABCDEF+Foo"), Name(b"F\xffoo"), b"Str", Name("")]))
        for key in ["Flags", "Ascent", "Descent", "ItalicAngle", "MissingWidth", "Leading"]:
            if r.random() < 0.7:
                d[key] = self.v(self.num())
        if r.random() < 0.9:
            d["FontBBox"] = self.v(self.nums(r.choice([4, 4, 4, 4, 3, 5])))
        return d

    def to_unicode(self):
        r = self.r
        if r.random() < 0.15:
            return Name(r.choice(["Identity-H", "Foo"]))
        size = r.choice([1, 2])
        lines = ["/CIDInit /ProcSet findresource begin begincmap 100 beginbfchar"]
        code = lambda: f"<{r.randrange(256):0{size * 2}x}>"
        lines += [f"{code()} <{r.choice(['0041', '00660069', '00a0', '0020', '263a', ''])}>"
                  for _ in range(r.randrange(12))]
        lines.append("endbfchar 1 beginbfrange")
        lines += [f"<{a:0{size * 2}x}> <{a + r.randrange(40):0{size * 2}x}> <{r.randrange(32, 9000):04x}>"
                  for a in (r.randrange(200) for _ in range(r.randrange(4)))]
        return self.stream("\n".join([*lines, "endbfrange endcmap"]).encode())

    def encoding(self):
        r = self.r
        if r.random() < 0.4:
            return Name(r.choice(ENCODINGS))
        d = {}
        if r.random() < 0.6:
            d["BaseEncoding"] = self.v(Name(r.choice(ENCODINGS)))
        diff = []
        for _ in range(r.randrange(30)):
            diff.append(self.v(r.choice([r.randrange(-2, 260), *map(Name, r.sample(GLYPHS, 5))])))
        d["Differences"] = self.v(diff)
        return d

    def type1_header(self):
        r = self.r
        if self.type1_files and r.random() < 0.4:
            data = r.choice(self.type1_files)
            return data if r.random() < 0.5 else self.mutate(data)
        parts = [b"/Encoding 256 array 0 1 255 {1 index exch /.notdef put} for"]
        glyphs = [g for g in GLYPHS if isinstance(g, str)]
        for _ in range(r.randrange(40)):
            parts.append(b"dup %d %s put" % (r.randrange(-1, 260), dump(Name(r.choice(glyphs)))))
        if r.random() < self.junk * 2:
            junk = [b"put", b"]", b"[1 2", b">>", b"<</A>>", b"<</A 1>>", b"true /B put", b"}", b"{"]
            for _ in range(r.randrange(1, 4)):
                parts.insert(r.randrange(len(parts) + 1), r.choice(junk))
        return b"\n".join(parts) + b"\nreadonly def"

    def simple(self, subtype):
        r, spec = self.r, {"Type": Name("Font"), "Subtype": Name(subtype)}
        if r.random() < 0.95:
            spec["BaseFont"] = self.v(Name(r.choice(STANDARD) if r.random() < 0.3 else "ABCDEF+Foo"))
        if r.random() < 0.85:
            spec["FirstChar"] = self.v(r.randrange(-3, 120))
        if r.random() < 0.85:
            spec["Widths"] = self.v(self.nums(r.randrange(200)))
        if r.random() < 0.6:
            spec["Encoding"] = self.v(self.encoding())
        if r.random() < 0.4:
            spec["ToUnicode"] = self.v(self.to_unicode())
        if subtype == "Type3":
            if r.random() < 0.95:
                spec["FontBBox"] = self.v(self.nums(4))
            matrix = r.choice([[0.001, 0, 0, 0.001, 0, 0], [1, 0, 0, -1, 0, 0], [0.01, 0.2, -3, 4, 5, 6]])
            spec["FontMatrix"] = self.v([self.v(x) for x in matrix])
        if r.random() < (0.9 if subtype != "Type3" else 0.4):
            descriptor = self.descriptor()
            if r.random() < 0.4:
                data = self.type1_header()
                attrs = {"Length1": self.v(r.choice([len(data)] * 5 + [-20, 0, 100]))}
                if r.random() < self.junk:
                    attrs = {}
                descriptor["FontFile"] = self.v(self.stream(data, **attrs))
            spec["FontDescriptor"] = self.v(descriptor)
        return spec

    def width_list(self, group):
        r, out = self.r, []
        for _ in range(r.randrange(25)):
            start = self.v(r.choice([r.randrange(-5, 300), r.randrange(65600), 12.0, 12.5]))
            if r.random() < 0.5:
                out += [start, self.v(self.nums(r.randrange(12)))]
            else:
                end = r.randrange(-5, 400) if r.random() < 0.97 else 66000
                out += [start, end, *self.nums(group)]
        return out

    def cid(self, vertical_bias=0.3):
        r = self.r
        spec = {"Type": Name("Font"), "Subtype": Name(r.choice(["CIDFontType0", "CIDFontType2"]))}
        if r.random() < 0.95:
            spec["BaseFont"] = self.v(Name("ABCDEF+Cid"))
        ordering = r.choice([b"Identity", b"Identity", b"UCS", b"Japan1", b"GB1", b"CNS1", b"Korea1",
                             b" Japan1\n", b"\xa0UCS\x1f", b"NoSuch"])
        info = {"Registry": self.v(b"Adobe"), "Ordering": self.v(ordering), "Supplement": 0}
        if r.random() < 0.95:
            spec["CIDSystemInfo"] = self.v(info)
        if r.random() < 0.95:
            descriptor = self.descriptor()
            if r.random() < 0.6:
                data = r.choice(self.font_files)
                data = self.mutate(data) if r.random() < 0.3 else data
                descriptor["FontFile2"] = self.v(self.stream(data))
            spec["FontDescriptor"] = self.v(descriptor)
        for key, group in [("W", 1), ("W2", 3)]:
            if r.random() < 0.8:
                spec[key] = self.v(self.width_list(group))
        if r.random() < 0.5:
            spec["DW"] = self.v(self.num())
        if r.random() < 0.5:
            spec["DW2"] = self.v(self.nums(2 if r.random() < 0.97 else 3))
        names = [n for n in CMAPS if n.endswith("V")] if r.random() < vertical_bias else CMAPS
        encoding = Name(r.choice(names))
        k = r.random()
        if k < 0.1:
            encoding = self.stream(b"begincmap endcmap", CMapName=encoding)
        elif k < 0.2:
            encoding = {"CMapName": self.v(encoding)}
        return spec, encoding

    def font(self):
        r = self.r
        self.junk = r.choice([0, 0, 0.01, 0.03, 0.1])
        kind = r.choice(["Type1", "MMType1", "TrueType", "Type3", "Odd", "cid", "Type0", "Type0", "Type0"])
        if kind == "cid":
            spec, spec["Encoding"] = self.cid_pair()
            return spec
        if kind != "Type0":
            return self.simple(kind)
        inner, encoding = self.cid()
        spec = {"Type": Name("Font"), "Subtype": Name("Type0"), "Encoding": self.v(encoding),
                "DescendantFonts": self.v([self.v(inner)])}
        if r.random() < 0.4:
            spec["ToUnicode"] = self.v(self.to_unicode())
        if r.random() < self.junk:
            del spec[r.choice(["Encoding", "DescendantFonts"])]
        return spec

    def cid_pair(self):
        spec, encoding = self.cid()
        return spec, encoding

    def build(self, count):
        self.fonts = [self.pdf.add(self.font()).objid for _ in range(count)]
        return self.pdf.build()


def sfnt(cmap, extra=b""):
    """A font file with only a cmap table."""
    header = b"\0\1\0\0" + struct.pack(">HHHH", 1, 16, 0, 0)
    return header + struct.pack(">4sLLL", b"cmap", 0, 28, len(cmap)) + cmap + extra
