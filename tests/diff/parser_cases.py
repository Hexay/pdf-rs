"""Seeded random and malformed inputs for tests/diff/parser.py."""

import functools
import io
import random
import struct
from pathlib import Path

from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfpage import PDFPage
from pdfminer.pdfparser import PDFParser
from pdfminer.pdftypes import stream_value

BUFSIZ = 4096

PUNCT = [b"[", b"]", b"<<", b">>", b"{", b"}", b"<", b">", b"(", b")", b"/", b"%", b"#", b"\\"]
SPACES = [b" ", b" ", b" ", b"\n", b"\r", b"\r\n", b"\t", b"\x0c", b"\x0b", b"\x00", b"\x1c", b"\x85", b"\xa0"]
WORDS = [
    b"true", b"false", b"null", b"R", b"obj", b"endobj", b"xref", b"startxref", b"trailer",
    b"BT", b"ET", b"Tj", b"TJ", b"T*", b"'", b'"', b"q", b"Q", b"cm", b"re", b"f*", b"def", b"put",
    b"begincmap", b"EI", b"ID", b"BI", b"stream", b"endstream", b"T\xffj", b"abc\x00d", b"x" * 40,
]  # fmt: skip
NAMES = [
    b"/", b"/F1", b"/Length", b"/F", b"/A85", b"/ASCII85Decode", b"/Type", b"/A#42", b"/A#4", b"/A#",
    b"/#", b"/#4G", b"/#41#42c", b"/#ff", b"/\xe9", b"/\xc3\xa9", b"/#c3#a9", b"/a\\'\"", b"/#27\x01",
    b"/\xed\xa0\x80", b"/\xf0\x9f\x98\x80", b"/A##41", b"/A#411", b"/" + b"n" * 40, b"/#0a#7f#c2#ad",
]  # fmt: skip
NUMBERS = [
    b"0", b"-0", b"+7", b"-", b"+", b".", b"-.", b"+.5", b"5.", b"-5.", b"--5", b"5-3", b"1e5", b"1.2.3",
    b"-0.0", b".0", b"0.1", b"123456789.123456789", b"9007199254740993.", b"0.1000000000000000055511151231257827",
    b"99999999999999999.5", b"00000000000000000000012", b"-9223372036854775808", b"9223372036854775807",
    b"1" * 310 + b".5", b"0." + b"0" * 330 + b"1", b"0." + b"0" * 320 + b"1", b"4.35", b"0.0000000000000000000001",
]  # fmt: skip
RARE_NUMBERS = [b"9223372036854775808", b"99999999999999999999", b"1" * 4300, b"1" * 4301, b"0" * 4301 + b"."]
ESCAPES = [
    b"\\n", b"\\(", b"\\)", b"\\\\", b"\\1", b"\\12", b"\\123", b"\\1234", b"\\377", b"\\8", b"\\q", b"\\\r",
    b"\\\n", b"\\\r\n", b"\\\r\r\n", b"\\\n\n", b"(", b"()", b"a", b"bc", b"\r\n", b"\xff", b"\\b\\t\\f\\r", b"'", b'"',
]  # fmt: skip
HEXES = [b"<>", b"<4>", b"<41 4\n2>", b"<414>", b"<4x1>", b"<zz>", b"<41>>", b"< >", b"<4\x001>", b"<aBcDeF09>"]
INLINE_KEYS = [b"/W 5", b"/H 3", b"/F /A85", b"/F [/A85 /Fl]", b"/F /AHx", b"/F []", b"/F ()", b"/F (a)", b"/F 5",
               b"/F << >>", b"/F /ASCII85Decode", b"/Filter /A85", b"/F true", b"/F foo", b"1 2", b"(k) 1", b"/F",
               b"[/a 1.5 (b)] 2", b"/D [0 1]", b"/F null"]  # fmt: skip
INLINE_DATA = [b"E", b"I", b"EI", b"EEI", b"EI ", b"\nEI\n", b"\r\nEI ", b"\n\nEI\r", b"\r\n\nEI Q", b"~>", b"~~>",
               b"~> ", b"\n~>\nEI ", b"xEIx", b"\x00\xff", b"abc", b"\r", b"\n", b" ", b"EI\x00", b"EI\x0b"]  # fmt: skip


def float_bits(x):
    return struct.pack(">d", x).hex()


def number(r):
    kind = r.random()
    if kind < 0.3:
        return str(r.randint(-10 ** r.randint(0, 6), 10 ** r.randint(0, 18))).encode()
    if kind < 0.7:
        return f"{r.uniform(-1, 1) * 10 ** r.randint(0, 9):.{r.randint(0, 18)}f}".encode()
    if kind < 0.72:
        return r.choice(RARE_NUMBERS)
    return r.choice(NUMBERS)


def string(r):
    return b"(" + b"".join(r.choices(ESCAPES, k=r.randint(0, 6))) + b")"


def reference(r):
    ident = r.choice([b"5", b"6", b"12", b"7", b"8", b"9", b"10", b"3.7", b"( 1_2 )", b"(+4)", b"(1__2)", b"/x", b"true"])
    return ident + b" 0 R"


def length(r, size):
    kind = r.random()
    if kind < 0.5:
        return str(max(0, size + r.choice([0, 0, 0, 1, -1, 2, 5, -7, 100]))).encode()
    return r.choice([b"0", b"-1", b"-20", b"-99999", b"true", b"5.0", b"/x", b"null", b"9999999999", b"100000", reference(r)])


def stream(r):
    body = b"".join(r.choices([b"abc", b"\r", b"\n", b"\r\n", b"endobj", b"end", b"stream", b" "], k=r.randint(0, 8)))
    attrs = r.choice([b"<< /Length %s >>" % length(r, len(body)), b"<<>>", b"[1]", b"", b"/A", b"<< /Length 3 /Length null >>"])
    head = r.choice([b"\n", b"\r\n", b"\r", b" x\n", b"", b"\r\r\n"])
    tail = r.choice([b"\n", b"\r\n", b"\r", b"", b" "])
    end = r.choice([b"endstream", b"endstream", b"endstream", b"endstrea", b"xxendstreamyy"])
    return attrs + b"stream" + head + body + r.choice([b"\n", b"\r\n", b"", b"\r"]) + end + tail + r.choice([b"endobj", b"", b"\n"])


def inline(r):
    keys = b" ".join(r.choices(INLINE_KEYS, k=r.randint(0, 3)))
    data = b"".join(r.choices(INLINE_DATA, k=r.randint(0, 9)))
    end = r.choice([b"\nEI ", b"EI\n", b"~>\n", b"", b"\r\nEI\r\nEI Q "])
    return b"BI " + keys + r.choice([b" ID ", b" ID\n", b" ID\r\n", b" ID", b" "]) + data + end


def nested(r, depth=0):
    items = [piece(r, depth + 1) for _ in range(r.randint(0, 5))]
    opening, closing = r.choice([(b"[", b"]"), (b"<<", b">>"), (b"{", b"}")])
    if opening == b"<<" and r.random() < 0.8:
        items = [r.choice(NAMES) + b" " + x for x in items if x]
    return opening + b" ".join(items) + closing


def piece(r, depth=0):
    kind = r.random()
    if kind < 0.3:
        return number(r)
    if kind < 0.42:
        return string(r)
    if kind < 0.52:
        return r.choice(NAMES)
    if kind < 0.57:
        return r.choice(HEXES)
    if kind < 0.72:
        return r.choice(WORDS)
    if kind < 0.78:
        return r.choice(PUNCT)
    if kind < 0.82:
        return b"%" + r.choice([b"c (x", b"", b"]"]) + r.choice([b"\n", b"\r", b"", b"\r\n"])
    if kind < 0.85:
        return reference(r)
    if kind < 0.87:
        return bytes(r.randrange(256) for _ in range(r.randint(1, 8)))
    return nested(r, depth) if depth < 4 else b"0"


def big_dict(r):
    """Large enough for the indexed dict builder, with repeated keys and nulls."""
    keys = r.choices([b"/K%d" % i for i in range(60)] + [b"5", b"(k)", b"/K#31"], k=r.randint(30, 90))
    return b"<<" + b" ".join(k + b" " + r.choice([number(r), b"null", b"/x"]) for k in keys) + b">>"


def deep(r):
    n = r.choice([5, 20, 60, 254, 256, 257, 300])
    opening, closing = r.choice([(b"[", b"]"), (b"{ 1 ", b"}"), (b"<< /a ", b">>"), (b"<< ", b" 1 >>")])
    if closing == b" 1 >>":
        n = min(n, 20)  # the original doubles the backslashes in the key at every level
    core = r.choice([b"1 2", b"(\\\\'\")1", b""])
    return opening * n + core + closing * (n + r.choice([0, 0, -1, 1]))


def soup(r, special=None):
    out = []
    for _ in range(r.randint(0, 25)):
        out.append(special(r) if special and r.random() < 0.2 else piece(r))
        if r.random() < 0.8:
            out.append(r.choice(SPACES))
    return b"".join(out)


def pad(r, data):
    """Puts a random point of `data` right at the end of one of the original's buffers."""
    cut = r.randint(0, len(data))
    fill = BUFSIZ * r.randint(1, 2) - cut
    if fill < 0:
        return data
    return r.choice([b" " * fill, b"1 " * (fill // 2) + b" " * (fill % 2), b"%" + b"x" * (fill - 2) + b"\n"]) + data


def escape_at_edge(r):
    text = b"(" + b"a" * r.randint(0, 3) + b"".join(r.choices([b"\\\r\n", b"\\\r", b"\n", b"\\101", b"\\"], k=3)) + b")"
    return pad(r, text)


def mutate(r, data):
    data = bytearray(data)
    for _ in range(r.randint(0, 6)):
        i = r.randint(0, len(data))
        data[i : i + r.choice([0, 1, 1, 5])] = r.choice([b"", r.choice(PUNCT), piece(r), bytes([r.randrange(256)])])
    return bytes(data)


def split(r, data):
    """Cuts data into content streams, some of them empty."""
    cuts = sorted(r.randint(0, len(data)) for _ in range(r.choice([0, 0, 1, 1, 2, 3, 8])))
    parts = [data[a:b] for a, b in zip([0, *cuts], [*cuts, len(data)])]
    if r.random() < 0.1:
        parts.insert(r.randint(0, len(parts)), b"")
    return parts if r.random() > 0.002 else []


@functools.lru_cache(maxsize=8)
def sample(path):
    """The file and its longest page's content."""
    data = Path(path).read_bytes()
    try:
        pages = PDFPage.create_pages(PDFDocument(PDFParser(io.BytesIO(data))))
        contents = [b"\n".join(stream_value(c).get_data() for c in p.contents) for _, p in zip(range(3), pages)]
    except Exception:
        contents = []
    return data, max(contents, key=len, default=b"")


def window(r, data, size):
    start = r.randint(0, max(0, len(data) - size))
    return data[start : start + size]


def random_ops(r, size):
    if r.random() < 0.5:
        return [r.choice("TOLOO")]
    ops = r.choices(["t", "o", "o", "l", "p1", "p2", "s"], k=r.randint(1, 12))
    return [op if op != "s" else f"s{r.randint(0, size + 3)}" for op in ops]


def random_case(r, samples):
    file, page = samples
    kind = r.random()
    if kind < 0.25:
        data = soup(r, inline)
    elif kind < 0.5:
        data = soup(r, stream)
    elif kind < 0.6:
        data = escape_at_edge(r)
    elif kind < 0.8:
        data = mutate(r, window(r, page, r.choice([50, 500, 5000])))
    else:
        data = mutate(r, window(r, file, r.choice([100, 1000, 6000])))
    if r.random() < 0.03:
        data += r.choice([big_dict, deep])(r) + r.choice([b" ", b" Do ", b" endobj "])
    if r.random() < 0.15:
        data = pad(r, data)
    mode = r.random()
    if mode < 0.45:
        return "content", split(r, data)
    if mode < 0.9:
        flags = r.choice(["000", "001", "100", "010", "010"])
        start = r.choice([0, 0, 0, r.randint(0, len(data) + 2)])
        return "ops", flags, start, random_ops(r, len(data)), data
    return ("stack", data) if mode < 0.97 else ("rev", data)


def random_cases(seed, count, pdfs):
    r = random.Random(seed)
    samples = [sample(p) for p in r.sample(pdfs, 3)]
    return [random_case(r, r.choice(samples)) for _ in range(count)]
