"""Handwritten documents for document.py: recursion, long chains and shared parser state."""


def document(objects, trailer=b"/Root 1 0 R", tail=b""):
    """A file with a correct xref table; `objects` maps ids to bodies."""
    out = bytearray(b"%PDF-1.4\n")
    offsets = {}
    for i, body in objects.items():
        offsets[i] = len(out)
        out += b"%d 0 obj\n" % i + body + b"\nendobj\n"
    start = len(out)
    out += b"xref\n"
    for i, at in offsets.items():
        out += b"%d 1\n%010d 00000 n \n" % (i, at)
    out += b"trailer\n<<" + trailer + b">>\n" + tail + b"startxref\n%d\n%%%%EOF\n" % start
    return bytes(out)


def raw(objects, trailer=b"/Root 1 0 R"):
    """No xref: the fallback scan has to find everything."""
    body = b"".join(b"%d 0 obj\n" % i + o + b"\nendobj\n" for i, o in objects)
    return b"%PDF-1.4\n" + body + b"trailer\n<<" + trailer + b">>\n"


CATALOG = b"<</Type /Catalog /Pages 2 0 R>>"
PAGE = b"<</Type /Page /Contents 9 0 R /MediaBox [0 0 %d 9]>>"


def stream(data, attrs=b""):
    return b"<<" + attrs + b">>\nstream\n" + data + b"\nendstream"


def page_tree(depth):
    objects = {1: CATALOG}
    for i in range(depth):
        objects[2 + i] = b"<</Type /Pages /Rotate %d /Kids [%d 0 R %d 0 R]>>" % (i, 3 + i, 2 + i)
    objects[2 + depth] = PAGE % 5
    return document(objects)


def label_tree(depth):
    objects = {1: b"<</Type /Catalog /Pages 2 0 R /PageLabels 10 0 R>>", 2: b"<</Type /Pages /Kids [3 0 R]>>", 3: PAGE % 1}
    for i in range(depth):
        objects[10 + i] = b"<</Nums [%d <</S /D /St %d>>] /Kids [%d 0 R]>>" % (i, i, 11 + i)
    return document(objects)


def length_chain(depth, loop=False):
    objects = {1: CATALOG, 2: b"<</Type /Pages /Kids [3 0 R]>>", 3: PAGE % 2}
    for i in range(depth):
        objects[10 + i] = stream(b"abc", b"/Length %d 0 R" % (11 + i))
    objects[10 + depth] = stream(b"x", b"/Length 10 0 R") if loop else b"3"
    return document(objects)


def prev_chain(count, loop=False):
    out = bytearray(b"%PDF-1.4\n1 0 obj\n" + CATALOG + b"\nendobj\n2 0 obj\n<</Type /Pages /Kids []>>\nendobj\n")
    prev = b""
    for i in range(count):
        at = len(out)
        if loop and i == 0:
            prev = b"/Prev %d" % at
        out += b"xref\n1 1\n%010d 00000 n \n" % 9 + b"trailer\n<</Root 1 0 R %s>>\n" % prev
        prev = b"/Prev %d" % at
    return bytes(out + b"startxref\n%d\n%%%%EOF\n" % at)


def fallback_stream(attrs, extra=()):
    """Object 5 is an object stream whose decoding needs other objects."""
    head = [(1, CATALOG), (2, b"<</Type /Pages /Kids [3 0 R 7 0 R]>>"), (4, b"/ASCIIHexDecode")]
    data = b"3 0 7 60 " + PAGE % 3 + b" " + PAGE % 4
    packed = stream(data.hex().encode() + b">", b"/Type /ObjStm /N 2 /First 9 " + attrs)
    return raw([*head, (5, packed), *extra, (6, PAGE % 6)])


def broken_xref_then_fallback(attrs, target=b"4 0 obj"):
    """The first section loads, its /Prev does not, so getobj works during the fallback scan."""
    body = fallback_stream(attrs, [(8, b"[/ASCIIHexDecode]")])
    at = body.index(target)
    start = len(body)
    table = b"xref\n4 1\n%010d 00000 n \ntrailer\n<</Root 1 0 R /Prev 99999999>>\nstartxref\n%d\n%%%%EOF\n"
    return body + table % (at, start)


def boxes():
    rects = [
        b"[0 0 1 (2.5)]", b"[0 0 1 ( 1_0 )]", b"[0 0 1 (x)]", b"[0 0 /A 1]", b"[(x) 0 /A 1]", b"(abcd)", b"(abc)", b"5",
        b"/A", b"<</1 0 /2 0 /3 0 /4.5 0>>", b"<</1 0 /2 0>>", b"<</1 0 /2 0 /a 0 /4 0>>", b"[0 0 1 1 9 0 R]", b"9 0 R",
        b"[9 0 R 9 0 R 9 0 R 9 0 R]", b"[0 0 1 9223372036854775807]", b"[null 0 0 0]", b"true", b"5 0 R", b"[[1] 0 0 0]",
        b"[0 0 1 (inf)]", b"[0 0 1 (nan)]", b"[0 0 1 -0.0]",
    ]  # fmt: skip
    for rect in rects:
        for key in (b"MediaBox", b"CropBox"):
            yield document({1: CATALOG, 2: b"<</Type /Pages /Kids [3 0 R]>>", 3: b"<</Type /Page /%s %s>>" % (key, rect), 5: stream(b"x", b"/Length 1")})


def edge_cases():
    yield b""
    yield b"%PDF"
    yield b"%PDF-1.4\nstartxref\n" + b"1" * 5000 + b"\n%%EOF"
    yield b"\nstartxref\n0\n"
    for depth in (5, 100, 290, 310, 1200):
        yield page_tree(depth)
        yield label_tree(depth)
    for depth in (3, 90, 110, 150):
        yield length_chain(depth)
        yield length_chain(depth, loop=True)
    for count in (2, 5, 390, 410, 1200):
        yield prev_chain(count)
        yield prev_chain(count, loop=True)
    for attrs in (b"/Filter 4 0 R", b"/Filter 8 0 R", b"/Filter [4 0 R]", b"/Filter /ASCIIHexDecode", b"/Filter 99 0 R"):
        yield fallback_stream(attrs)
        yield broken_xref_then_fallback(attrs)
    # Object 4 is not where the table says, so every attempt moves the scan back: an endless loop.
    yield broken_xref_then_fallback(b"/Filter /AHx /DP 4 0 R", b"2 0 obj")
    yield broken_xref_then_fallback(b"/Filter /AHx /DP 4 0 R", b"6 0 obj")
    tree = {1: CATALOG, 2: b"<</Type /Pages /Kids [3 0 R]>>", 3: PAGE % 7}
    yield document(tree | {5: b"5 0 R", 6: b"7 0 R", 7: b"6 0 R", 8: b"[8 0 R]", 9: b"<</A 9 0 R>>"})
    yield document(tree | {5: b"[" * 200 + b"]" * 200, 6: b"[" * 900 + b"]" * 900})
    for n in (b"2.0", b"9.5", b"true", b"(x)", b"-1", b"[1]", b"2 0 R", b"/A", b"1"):
        for header in (b"3 0 4 9 ", b"3.0 0 4 9 ", b"/A 0 4 9 ", b"(k) 0 true 9 ", b"[3] 0 4 9 ", b"3 0 3 9 "):
            packed = stream(header + b"<</Type /Page>> <</Type /Page>>", b"/Type /ObjStm /First 9 /N " + n)
            yield raw([(1, CATALOG), (2, b"<</Type /Pages /Kids [3 0 R 4 0 R]>>"), (5, packed)])
            yield raw([(1, b"<</Type /Catalog>>"), (5, packed)])
    # The trailer ends the file without a keyword that would flush it.
    for end in (b"<</Root 1 0 R>>", b"<</Root 1 0 R>>\n", b"<</Root 1 0 R", b"(abc", b"", b"1 0 R\n", b"<</Root 1 0 R>> [\n", b"<<>> /Fo#4"):
        yield b"%PDF-1.4\n1 0 obj\n" + CATALOG + b"\nendobj\ntrailer\n" + end
    yield from boxes()
