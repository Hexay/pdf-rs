"""Small generated PDFs: text pages, optionally with a page on which pdfminer raises."""

FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"
# get_font does spec["DescendantFonts"] without a check: KeyError while processing the page.
BROKEN_FONT = b"<</Type/Font/Subtype/Type0/BaseFont/X>>"


def pdf(texts: list[bytes], broken: int | None = None, catalog: bytes = b"") -> bytes:
    objects = [b"", b""]
    kids = []
    for i, text in enumerate(texts):
        font = BROKEN_FONT if i == broken else FONT
        content = b"BT /F 12 Tf 72 700 Td (" + text + b") Tj ET 10 10 50 60 re S"
        number = len(objects) + 1
        kids.append(b"%d 0 R" % number)
        objects.append(
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F %s>>>>>>" % (number + 1, font)
        )
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(content), content))
    objects[0] = b"<</Type/Catalog/Pages 2 0 R" + catalog + b">>"
    objects[1] = b"<</Type/Pages/Count %d/Kids[%s]>>" % (len(kids), b" ".join(kids))
    return assemble(objects)


def assemble(objects: list[bytes]) -> bytes:
    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<</Size %d/Root 1 0 R>>\n" % (len(objects) + 1)
    return bytes(out + b"startxref\n%d\n%%%%EOF\n" % xref)


FOUR_PAGES = pdf([b"one \\225 a", b"two", b"three\\015", b"four"])
RAISES_ON_THIRD = pdf([b"one", b"two", b"three", b"four"], broken=2)
IMAGE_CONTENT = b"BT /F 12 Tf 72 700 Td (text) Tj ET q 9 0 0 9 50 50 cm /I Do Q"
IMAGE_PAGE = assemble(
    [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F %s>>/XObject<</I 5 0 R>>>>>>" % FONT,
        b"<</Length %d>>stream\n%s\nendstream" % (len(IMAGE_CONTENT), IMAGE_CONTENT),
        b"<</Type/XObject/Subtype/Image/Width 1/Height 1/BitsPerComponent 8/ColorSpace 6 0 R"
        b"/Length 1>>stream\nx\nendstream",
        b"[/Indexed/DeviceGray 0<00>]",
    ]
)
