"""Seeded random and malformed content scripts for tests/diff/interp.py."""

from types import SimpleNamespace

from pdfminer import pdfinterp
from pdfminer.pdftypes import PDFObjectNotFound, PDFObjRef, PDFStream
from pdfminer.psparser import KWD, LIT

NARGS = {
    name[3:]: getattr(pdfinterp.PDFPageInterpreter, name).__code__.co_argcount - 1
    for name in dir(pdfinterp.PDFPageInterpreter)
    if name.startswith("do_")
}
SPELLINGS = {
    "T_a": ["T*", "T_a"], "f_a": ["f*", "f_a"], "B_a": ["B*", "B_a"], "b_a": ["b*", "b_a"],
    "W_a": ["W*", "W_a"], "_q": ["'", "_q"], "_w": ['"', "_w"],
}  # fmt: skip
ODD_KEYWORDS = [
    b"\xffTj", b"T\xc3j", b"\xe2\x82q", b"\xc3\xa9q", b"q\xc3\xa9", b"\xed\xa0\x80Q", b"\xff",
    b"T'", b"'*", b"*", b'""', b"__q", b"T_q", b"foo", b"do_q", b"q\x00", b"Q ", b"TJx", b"F*",
    b"\xf0\x9f\x98BT", b"\x80T\x80*\x80", b"\xf4\x90\x80\x80S",
]  # fmt: skip
NUMERIC_BYTES = [
    b"12", b" 1.5 ", b"1_0", b"1__0", b"inf", b"-Infinity", b"nan", b"1e3", b"0x10", b"", b"abc",
    b"+.5", b"5.", b".", b"1e400", b"\x0b7\x1c", b"\xb2", b"1 2",
]  # fmt: skip
FONT_NAMES = ["F1", "F2", "F3", "F4", "12", "1.5", "True", "None", "b'F1'"]
SPACES = [
    "DeviceGray", "DeviceRGB", "DeviceCMYK", "Pattern", "Lab", "CalRGB", "Indexed", "Separation",
    "CS0", "CS1", "CS2", "CS3", "Nope",
]  # fmt: skip
WEIGHTS = {"Tj": 8, "TJ": 8, "Tf": 5, "Do": 5, "Tm": 3, "Td": 3, "q": 3, "Q": 3, "cm": 2,
           "scn": 3, "SCN": 3, "cs": 3, "CS": 3, "re": 2, "EI": 2}  # fmt: skip


class FakeFont:
    def __init__(self, _rsrcmgr, spec):
        if spec.get("Broken"):
            raise RuntimeError
        self.multibyte, self.vertical = bool(spec.get("M")), bool(spec.get("V"))
        self.int_advance = bool(spec.get("Int"))

    def is_multibyte(self):
        return self.multibyte

    def is_vertical(self):
        return self.vertical

    def decode(self, data):
        if self.multibyte:
            return [data[i] << 8 | data[i + 1] for i in range(0, len(data) - 1, 2)]
        return data


class ScriptParser:
    def __init__(self, streams, scripts):
        if not streams:
            raise pdfinterp.PSEOF
        self.items = [o for s in streams for o in scripts[s.objid]][::-1]

    def nextobject(self):
        if not self.items:
            raise pdfinterp.PSEOF
        return 0, self.items.pop()


class Generator:
    def __init__(self, rng):
        self.rng = rng
        self.table = {}
        self.scripts = {}
        self.doc = SimpleNamespace(getobj=self.getobj)
        # Most cases are nearly well formed, so that they get past the first exception.
        self.junk = rng.choice([0, 0, 0.002, 0.02, 0.2])
        self.names = list(WEIGHTS) + list(NARGS)
        self.weights = list(WEIGHTS.values()) + [1] * len(NARGS)

    def getobj(self, objid):
        if objid not in self.table:
            raise PDFObjectNotFound
        return self.table[objid]

    def odd(self, scale=1.0):
        return self.rng.random() < self.junk * scale

    def ref(self, objid):
        return PDFObjRef(self.doc, objid)

    def maybe_ref(self, value):
        if self.rng.random() < 0.7:
            return value
        objid = self.rng.randrange(1000, 100000)
        self.table[objid] = value
        return self.ref(objid)

    def number(self):
        r = self.rng
        kind = r.randrange(12)
        if kind < 5:
            return r.randint(-20, 700)
        if kind < 10:
            return round(r.uniform(-50, 700), r.randrange(5))
        if kind == 10:
            return r.choice([0, 1, -1, 0.0, -0.0, 0.5, 1.0])
        big = [1e300, -1e200, 1e-320, 2**31, -(2**33) + 1, 2**60 + 1, True, False, float("inf")]
        return r.choice(big) if self.odd(20) else r.uniform(-1, 1)

    def anything(self, depth=0):
        r = self.rng
        kind = r.randrange(9 if depth < 2 else 6)
        if kind < 2:
            return self.number()
        if kind == 2:
            return r.choice(NUMERIC_BYTES)
        if kind == 3:
            return LIT(r.choice(FONT_NAMES + SPACES + ["X1", "é"]))
        if kind == 4:
            return LIT(b"\xff\xfe" + bytes([r.randrange(128)]))
        if kind == 5:
            return r.choice([None, True, False, KWD(b"foo")]) if depth else r.random() < 0.5
        if kind == 6:
            return {"MCID": r.randrange(9), "x": self.anything(depth + 1)}
        if kind == 7:
            return self.inline_image()
        return [self.anything(depth + 1) for _ in range(r.randrange(7))]

    def arg(self, value):
        return self.anything() if self.odd() else value

    def string(self):
        r = self.rng
        return bytes(r.choice([32, r.randrange(256), 0]) for _ in range(r.randrange(7)))

    def inline_image(self):
        attrs = {"W": 1, "H": 2, "CS": LIT("G")}
        if self.rng.random() < 0.3:
            del attrs[self.rng.choice(["W", "H"])]
        return PDFStream(attrs, b"")

    def operands(self, name):
        r = self.rng
        pick = r.choice
        if name in ("Tj", "_q"):
            return [self.string()]
        if name == "TJ":
            return [[self.arg(pick([self.string(), self.number()])) for _ in range(r.randrange(6))]]
        if name == "_w":
            return [self.number(), self.number(), self.string()]
        if name == "Tf":
            return [LIT(pick(FONT_NAMES)), self.number()]
        if name == "Do":
            return [LIT(pick(["X1", "X2", "X3", "X4", "X5", "Nope"]))]
        if name in ("cs", "CS"):
            return [LIT(pick(SPACES))]
        if name in ("scn", "SCN", "sc", "SC"):
            tail = [LIT("P1")] if r.random() < 0.4 else []
            return [self.number() for _ in range(pick([0, 1, 1, 3, 4, 5]))] + tail
        if name in ("BMC", "MP", "ri", "gs", "sh"):
            return [LIT("Span")]
        if name in ("BDC", "DP"):
            return [LIT("Span"), pick([{"MCID": r.randrange(5)}, LIT("MC0")])]
        if name == "EI":
            return [self.inline_image()]
        if name == "d":
            return [[self.number() for _ in range(r.randrange(3))], self.number()]
        return [self.number() for _ in range(NARGS[name])]

    def script(self, length):
        r = self.rng
        out = []
        if r.random() < 0.8:
            out += [LIT("F1"), r.randint(1, 20), KWD(b"Tf")]
        for name in r.choices(self.names, self.weights, k=length):
            args = [self.arg(a) for a in self.operands(name)]
            if self.odd():
                args = args[: r.randrange(len(args) + 1)]
            if self.odd():
                args.insert(0, self.anything())
            out += args
            keyword = r.choice(ODD_KEYWORDS) if self.odd(2) else None
            out.append(KWD(keyword or r.choice(SPELLINGS.get(name, [name])).encode()))
        return out

    def stream(self, objid, attrs, length):
        stream = PDFStream(attrs, b"")
        stream.set_objid(objid, 0)
        self.table[objid] = stream
        self.scripts[objid] = self.script(length)
        return stream

    def font(self):
        r = self.rng
        spec = {"Subtype": LIT(r.choice(["Type1", "TrueType", "Type3", "CIDFontType0", "Odd"]))}
        spec |= {k: 1 for k in ("M", "V", "Int") if r.random() < 0.3}
        if self.odd(0.2):
            spec["Broken"] = True
        if self.odd(0.5):
            return self.anything()
        return self.maybe_ref(spec)

    def space(self):
        r = self.rng
        icc = PDFStream({"N": self.arg(r.choice([1, 3, 4, 0, -1, -2, 5]))}, b"")
        if self.odd(0.3):
            icc.attrs = {}
        names = [LIT(s) for s in SPACES] + [LIT("ICCBased"), LIT("DeviceN")]
        choices = [
            [LIT("ICCBased"), self.maybe_ref(icc)],
            [LIT("DeviceN"), self.maybe_ref([LIT("a")] * r.randrange(5)), LIT("DeviceCMYK")],
            [r.choice(names), LIT("DeviceRGB")],
            r.choice(names),
        ]
        if self.odd():
            choices = [[], [LIT("ICCBased")], [LIT("ICCBased"), 3], self.anything(), [self.ref(7)]]
        return self.maybe_ref(r.choice(choices))

    def resources(self):
        r = self.rng
        # Weighted towards the bottom of the form chain, to bound the total work.
        forms = {f"X{i}": self.ref(r.choice([100 + i, 104, 105, 106])) for i in range(1, 6)}
        res = {
            "ProcSet": [LIT("PDF"), LIT("Text")],
            "Font": self.maybe_ref({n: self.font() for n in FONT_NAMES if r.random() < 0.7}),
            "ColorSpace": self.maybe_ref({n: self.space() for n in SPACES if r.random() < 0.4}),
            "XObject": self.maybe_ref(forms),
        }
        for key in list(res):
            if self.odd(0.5):
                res[key] = self.anything()
            elif r.random() < 0.05:
                del res[key]
        return res

    def form(self, objid):
        r = self.rng
        attrs = {
            "Subtype": LIT("Form"),
            "BBox": self.maybe_ref([self.arg(self.number()) for _ in range(4)]),
        }
        if r.random() < 0.7:
            attrs["Matrix"] = self.maybe_ref([self.arg(self.number()) for _ in range(6)])
        if r.random() < 0.6:
            attrs["Resources"] = r.choice([self.maybe_ref(self.resources()), {}])
        for key in ("BBox", "Matrix", "Resources", "Subtype"):
            if self.odd():
                attrs[key] = r.choice([self.anything(), [1, 2, 3], self.ref(999999)])
        self.stream(objid, attrs, r.randrange(1, 12))

    def case(self):
        """Returns (resources, contents, page or None, ctm)."""
        r = self.rng
        for objid in range(101, 105):
            self.form(objid)
        image = {"Subtype": LIT("Image"), "Width": 3, "Height": 4}
        if r.random() < 0.2:
            del image["Height"]
        self.stream(105, image, 1)
        self.table[106] = r.choice([None, 5, {"Subtype": LIT("Form")}])
        contents = []
        for objid in range(1, r.randrange(2, 4)):
            self.stream(objid, {}, r.randrange(5, 60))
            contents.append(self.ref(objid))
        if self.odd(3):
            contents.append(r.choice([self.ref(5555), 3, self.ref(1), PDFStream({}, b"q")]))
        resources = self.resources()
        if self.odd(0.5):
            resources = r.choice([None, {}, [], [1], 7, LIT("x"), b""])
        if r.random() < 0.5:
            box = tuple(float(self.number()) for _ in range(4))
            rotate = r.choice([0, 90, 180, 270, 45])
            page = SimpleNamespace(
                mediabox=box, rotate=rotate, resources=resources, contents=contents
            )
            return resources, contents, page, None
        ctm = (1, 0, 0, 1, 0, 0)
        if r.random() < 0.5:
            ctm = tuple(n if abs(n) < 2**53 else 2 for n in (+self.number() for _ in range(6)))
        return resources, contents, None, ctm


def nested_forms(generator, depth):
    """A chain of `depth` forms, each invoking the next."""
    for i in range(depth):
        attrs = {
            "Subtype": LIT("Form"),
            "BBox": [0, 0, 1, 1],
            "Resources": {"XObject": {"X": generator.ref(i + 1)}},
        }
        generator.stream(i, attrs, 0)
        generator.scripts[i] = [LIT("X"), KWD(b"Do")]
    return {"XObject": {"X": generator.ref(1)}}, [generator.ref(0)], None, (1, 0, 0, 1, 0, 0)
