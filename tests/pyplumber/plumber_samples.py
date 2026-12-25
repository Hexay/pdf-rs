"""Small PDFs built in memory."""


def pdf(*contents: bytes, info: bytes = b"<< /Title (T) >>", page: bytes = b"") -> bytes:
    """One page per content stream; `page` is added to every page dictionary."""
    count = len(contents)
    kids = b" ".join(b"%d 0 R" % (5 + 2 * i) for i in range(count))
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [%s] /Count %d >>" % (kids, count),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        info,
    ]
    for i, content in enumerate(contents):
        objects.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Contents %d 0 R "
            b"/Resources << /Font << /F1 3 0 R >> >> %s >>" % (6 + 2 * i, page)
        )
        objects.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content))
    out, offsets = bytearray(b"%PDF-1.4\n"), []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R /Info 4 0 R >>\n" % (len(objects) + 1)
    return bytes(out + b"startxref\n%d\n%%%%EOF" % start)


def text(line: str, x: int = 20, y: int = 250) -> bytes:
    return b"BT /F1 12 Tf %d %d Td (%s) Tj ET\n" % (x, y, line.encode("latin-1"))


PROSE = b"".join(text(f"Line {i} of some ordinary prose, nothing tabular.", y=280 - 15 * i) for i in range(6))
GRID = (
    b"".join(b"20 %d m 320 %d l S\n" % (y, y) for y in (280, 250, 220, 190))
    + b"".join(b"%d 190 m %d 280 l S\n" % (x, x) for x in (20, 120, 220, 320))
    + b"".join(
        text(f"r{row}c{col}", 30 + 100 * col, 260 - 30 * row) for row in range(3) for col in range(3)
    )
)
RECT = b"0.5 g 200 20 50 40 re f\n"
