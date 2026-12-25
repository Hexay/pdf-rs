"""Seeded TrueType cmap tables in every format pdfminer reads, for font.py."""

import struct

from font_gen import sfnt


def u16s(values):
    return struct.pack(f">{len(values)}H", *(v & 0xFFFF for v in values))


def format_0(r):
    return struct.pack(">HHH", 0, 262, 0) + bytes(r.randrange(256) for _ in range(256))


def format_2(r):
    nhdrs = r.randrange(1, 6)
    keys = [r.randrange(nhdrs) * 8 + r.choice([0, 0, 0, 3]) for _ in range(256)]
    out = struct.pack(">HHH", 2, 0, 0) + u16s(keys)
    for i in range(max(keys) // 8 + 1):
        count = r.choice([0, r.randrange(1, 60)])
        out += struct.pack(">HHhH", r.randrange(256), count, r.randrange(-50, 50), r.randrange(80))
    return out + u16s([r.choice([0, r.randrange(300)]) for _ in range(r.randrange(100, 200))])


def format_4(r):
    n = r.randrange(0, 12)
    starts = [r.choice([r.randrange(300), r.randrange(65000), 0xD7F0, 0x20, 0xA0]) for _ in range(n)]
    ends = [min(s + r.choice([-1, 0, 5, r.randrange(120)]), 0xFFFF) for s in starts]
    deltas = [r.randrange(65536) if r.random() < 0.6 else -s + 3 for s in starts]
    offsets = [0 if r.random() < 0.6 else 2 * r.randrange(1, 40) for _ in range(n)]
    head = struct.pack(">HHHHHHH", 4, 0, 0, n * 2 + r.choice([0, 0, 1]), 0, 0, 0)
    glyphs = u16s([r.choice([0, r.randrange(500)]) for _ in range(r.randrange(40, 300))])
    return head + u16s(ends) + b"\0\0" + u16s(starts) + u16s(deltas) + u16s(offsets) + glyphs


def format_6(r):
    n = r.randrange(200)
    head = struct.pack(">HHHHH", 6, 0, 0, r.choice([32, 0xA0, r.randrange(65536)]), n)
    return head + u16s([r.randrange(300) for _ in range(n)])


def format_10(r):
    n = r.randrange(200)
    first = r.choice([32, 0x1F600, 0x10FFF0, r.randrange(70000), 0xFFFFFFF0])
    return struct.pack(">HHIIII", 10, 0, 0, 0, first, n) + u16s([r.randrange(300) for _ in range(n)])


def format_12(r):
    n = r.randrange(8)
    out = struct.pack(">HHIII", 12, 0, 0, 0, n)
    for _ in range(n):
        first = r.choice([32, 0xA0, 0x1F600, 0xD7F0, r.randrange(70000), 0x10FFF0])
        last = max(first + r.choice([-1, 0, r.randrange(200)]), 0)
        out += struct.pack(">III", first, last, r.choice([3, r.randrange(70000), 0xFFFFFFF8]))
    return out


FORMATS = [format_0, format_2, format_4, format_4, format_6, format_10, format_12]


def random_font(r):
    subtables = []
    for _ in range(r.choice([0, 1, 1, 2, 2, 3])):
        platform, encoding = r.choice([(0, 0), (0, 3), (3, 1), (3, 10), (3, 0), (1, 0)])
        data = r.choice(FORMATS)(r)
        if r.random() < 0.03:
            data = struct.pack(">H", r.choice([1, 8, 13, 14])) + data[2:]
        subtables.append((platform, encoding, data))
    directory, body = b"", b""
    base = 4 + 8 * len(subtables)
    for platform, encoding, data in subtables:
        directory += struct.pack(">HHL", platform, encoding, base + len(body))
        body += data
    font = bytearray(sfnt(struct.pack(">HH", 0, len(subtables)) + directory + body))
    for _ in range(r.choice([0, 0, 0, 1, 4])):
        font[r.randrange(len(font))] = r.randrange(256)
    return bytes(font[: r.randrange(len(font) + 1)] if r.random() < 0.15 else font)
