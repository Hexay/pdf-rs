"""Seeded random CMap programs and map names for cmap.py."""

import random
import re
from pathlib import Path

from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfparser import PDFParser
from pdfminer.pdftypes import PDFStream

GLYPHS = [b"/A", b"/space", b"/nbspace", b"/f_i", b"/Lcommaaccent", b"/no#73uch", b"/a#ff", b"/"]
KEYWORDS = (
    "begincmap endcmap usecmap def begincodespacerange endcodespacerange begincidrange endcidrange "
    "begincidchar endcidchar beginbfrange endbfrange beginbfchar endbfchar beginnotdefrange "
    "endnotdefrange findresource begin end dict currentdict true false null"
).encode().split()
SPACES = [b" ", b" ", b"\n", b"\r\n", b"", b"\t", b" % comment\n", b"\0", b"\x0b"]


def hex_string(rng: random.Random, data: bytes) -> bytes:
    text = data.hex()
    if rng.random() < 0.3:
        text = text.upper()
    if rng.random() < 0.05:
        i = rng.randint(0, len(text))
        text = text[:i] + rng.choice([" ", "\n", "0", "a", "g", "\0", "<"]) + text[i:]
    return b"<" + text.encode() + rng.choice([b">"] * 60 + [b"", b">>", b" >"])


def literal_string(rng: random.Random, data: bytes) -> bytes:
    out = bytearray(b"(")
    for byte in data:
        if rng.random() < 0.3:
            out += b"\\%03o" % byte
        elif byte in b"()\\":
            out += b"\\" + bytes([byte])
        else:
            out.append(byte)
    if rng.random() < 0.1:
        out += rng.choice([b"\\\r\n", b"\\\n", b"\\x", b"\\7", b"\\400", b"(a)", b"("])
    return bytes(out + b")")


def string(rng: random.Random, data: bytes) -> bytes:
    return literal_string(rng, data) if rng.random() < 0.05 else hex_string(rng, data)


def code(rng: random.Random, length: int | None = None) -> bytes:
    if length is None:
        length = rng.choice([1, 2, 2, 2, 2, 3, 4, 4, 0, 5, 6, 8, 9, 17])
    value = rng.choice([0, 1, 0x20, 0x41, 0xA0, 0xFE, 0xFFFF, 0xD83D, 0xDE00, rng.getrandbits(16)])
    if length > 2:
        value = rng.choice([value, value << 16 | rng.getrandbits(16), 0xD83DDE00, 0xFFFFFFF0, rng.getrandbits(8 * length)])
    return (value % 256**length).to_bytes(length, "big")


def atom(rng: random.Random, depth: int = 0) -> bytes:
    kind = rng.randrange(12 if depth < 3 else 9)
    if kind < 3:
        return string(rng, code(rng))
    if kind < 5:
        return rng.choice(GLYPHS)
    if kind == 5:
        return str(rng.choice([0, 1, -1, 65, 160, 32, 0xD800, 0x10FFFF, 0x110000, rng.getrandbits(20), 2**63 - 1])).encode()
    if kind == 6:
        return rng.choice([b"1.5", b"-.0", b".", b"+", b"--1", b"4.", b"12345678901234567890123"])
    if kind == 7:
        return rng.choice([b"true", b"false", b"null", b"foo", b"'", b")", b"]", b">>", b"}"])
    if kind == 8:
        return rng.choice([b"[", b"<<", b"{"]) if rng.random() < 0.1 else b"7"
    opening, closing = rng.choice([(b"[", b"]"), (b"[", b"]"), (b"<<", b">>"), (b"{", b"}")])
    count = rng.randint(0, 4)
    if opening == b"<<" and rng.random() < 0.95:
        count &= ~1
    return opening + b" ".join(atom(rng, depth + 1) for _ in range(count)) + closing


def shifted(rng: random.Random, start: bytes) -> bytes:
    """A plausible range end."""
    if not start or rng.random() < 0.05:
        return code(rng)
    step = rng.choice([0, 0, 1, 2, 5, 40, 255, -1, 300])
    return ((int.from_bytes(start, "big") + step) % 256 ** len(start)).to_bytes(len(start), "big")


def section(rng: random.Random) -> list[bytes]:
    kind = rng.choice(["bfchar", "bfrange", "bfrange", "cidrange", "cidchar", "notdefrange", "codespacerange"])
    parts = [b"%d" % rng.randint(0, 9), f"begin{kind}".encode()]
    for _ in range(rng.randint(0, 6)):
        start = code(rng)
        if kind == "bfchar":
            row = [string(rng, start), string(rng, code(rng))]
        elif kind == "cidchar":
            row = [str(rng.randint(-2, 9999)).encode(), string(rng, start)]
        else:
            end = shifted(rng, start)
            row = [string(rng, start), string(rng, end)]
            if kind != "bfrange":
                row.append(rng.choice([str(rng.randint(-2, 9999)).encode(), b"true"]))
            elif rng.random() < 0.6:
                row.append(string(rng, code(rng)))
            else:
                span = int.from_bytes(end, "big") - int.from_bytes(start, "big") + 1
                size = max(0, min(span, 50)) + (rng.randint(-1, 1) if rng.random() < 0.2 else 0)
                fill = [string(rng, code(rng, rng.choice([2, 2, 4]))) for _ in range(size)]
                if fill and rng.random() < 0.3:
                    fill[rng.randrange(len(fill))] = atom(rng, 1)
                row.append(b"[" + rng.choice([b" ", b""]).join(fill) + b"]")
        if rng.random() < 0.04:
            row[rng.randrange(len(row))] = atom(rng)
        if rng.random() < 0.01:
            row.pop()
        parts += row
    if rng.random() < 0.97:
        parts.append(f"end{kind}".encode())
    return parts


def cmap_program(rng: random.Random, maps: list[str]) -> bytes:
    parts: list[bytes] = []
    for _ in range(rng.randint(1, 5)):
        roll = rng.random()
        if roll < 0.75:
            parts += section(rng)
        elif roll < 0.82:
            name = rng.choice([*maps, "Identity-H", "OneByteIdentityV", "nope", "x#2f..#2fH", "to-unicode-Adobe-GB1"])
            parts += [b"/" + name.encode(), b"usecmap"]
        elif roll < 0.90:
            parts += [rng.choice([b"/WMode", b"/CMapName", b"(WMode)"]), atom(rng), b"def"]
        elif roll < 0.96:
            parts.append(rng.choice(KEYWORDS))
        else:
            parts.append(atom(rng))
    if rng.random() < 0.05:
        parts.insert(0, b"%" + b"x" * rng.randint(4060, 4095) + b"\n")
    out = bytearray()
    for part in parts:
        out += part + (rng.choice(SPACES) if rng.random() < 0.15 else b" ")
    return bytes(out)


def damage(rng: random.Random, data: bytes) -> bytes:
    out = bytearray(data)
    for _ in range(rng.randint(1, 3)):
        i = rng.randint(0, len(out))
        kind = rng.randrange(5)
        if kind == 0:
            del out[i:]
        elif kind == 1:
            del out[i : i + rng.randint(1, 12)]
        elif kind == 2:
            out[i : i + 1] = bytes([rng.choice(b"<>[](){}/%\\# \r\n0fg\0\xa0")])
        elif kind == 3:
            out[i:i] = b" " + rng.choice(KEYWORDS) + b" "
        else:
            j = rng.randint(0, len(out))
            out[i:i] = out[j : j + rng.randint(1, 60)]
    return bytes(out)


def name_variants(rng: random.Random, maps: list[str], count: int):
    pieces = ["..", ".", "", "x", "cmap", "CMAP", "pdfminer", "...", ". ", " ", "README.txt", "H.json.gz", "x.", "x ", "é"]
    fixed = [*maps, "", "nope", "H\0", "\0", "Identity-H\0", "identity-h", "Adobe-GB1", "Adobe-Japan1", "/", "\\", ":", "C:H", "C:/H", "NUL", "a" * 300]
    yield from fixed
    for _ in range(count):
        name = rng.choice(fixed)
        roll = rng.random()
        if roll < 0.15:
            name = rng.choice([name.lower(), name.upper(), name.swapcase()])
        elif roll < 0.25:
            i = rng.randint(0, len(name))
            name = name[:i] + rng.choice([" ", ".", "\0", "x", "\u212a", "\t", "*"]) + name[i:]
        else:
            path = rng.choices(pieces, k=rng.randint(1, 5))
            name = "".join(p + rng.choice("///\\") for p in path) + name
        yield name


def random_file_cmap(rng: random.Random) -> tuple:
    alphabet = "\0AB\x7f\xff\u0100"
    ops = [
        ("".join(rng.choices(alphabet, k=rng.randint(rng.random() > 0.02, 3))), rng.randint(-9, 99999))
        for _ in range(rng.randint(0, 12))
    ]
    return ("A", ops, bytes(rng.choices(b"\0AB\x7f\xffC", k=60)))


def corpus_cmaps(root: Path) -> list[bytes]:
    found = {}
    for path in sorted(root.rglob("*.pdf")):
        try:
            with path.open("rb") as fp:
                doc = PDFDocument(PDFParser(fp))
                ids = {i for xref in doc.xrefs for i in xref.get_objids()}
                for objid in ids:
                    try:
                        obj = doc.getobj(objid)
                        data = obj.get_data() if isinstance(obj, PDFStream) else b""
                    except Exception:
                        continue
                    if re.search(rb"begincmap|beginbf|begincid", data):
                        found[data] = path.name
        except Exception:
            continue
    return list(found)
