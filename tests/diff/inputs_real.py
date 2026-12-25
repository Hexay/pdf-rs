"""Filter calls recorded from real PDFs, as (name, int parameters, data)."""

import pathlib
import zlib

from pdfminer import pdftypes
from pdfminer.pdfdocument import PDFDocument
from pdfminer.pdfparser import PDFParser


class Recorder:
    """Stands in for the filter functions of pdftypes while documents are decoded."""

    def __init__(self):
        self.cases = {}
        self.originals = {}

    def add(self, name, args, data):
        self.cases[(name, args, bytes(data))] = None

    def __enter__(self):
        def wrap(attribute, describe):
            original = getattr(pdftypes, attribute)
            self.originals[attribute] = original

            def wrapper(*args):
                self.add(*describe(*args))
                return original(*args)

            setattr(pdftypes, attribute, wrapper)

        for attribute, name in (
            ("lzwdecode", "lzw"),
            ("ascii85decode", "ascii85"),
            ("asciihexdecode", "asciihex"),
            ("rldecode", "runlength"),
        ):
            wrap(attribute, lambda data, name=name: (name, (), data))
        wrap("ccittfaxdecode", lambda data, params: ("ccitt", ccitt_args(params), data))
        wrap("apply_tiff_predictor", lambda *a: ("tiff", a[:3], a[3]))
        wrap("apply_png_predictor", lambda *a: ("png", a[1:4], a[4]))

        recorder = self

        class Zlib:
            error = zlib.error
            decompressobj = staticmethod(zlib.decompressobj)

            @staticmethod
            def decompress(data):
                recorder.add("flate", (), data)
                return zlib.decompress(data)

        self.originals["zlib"] = zlib
        pdftypes.zlib = Zlib
        return self

    def __exit__(self, *_):
        for attribute, original in self.originals.items():
            setattr(pdftypes, attribute, original)


def ccitt_args(params):
    return (
        params.get("K", 0),
        params.get("Columns", 1728),
        int(bool(params.get("EncodedByteAlign"))),
        int(bool(params.get("BlackIs1"))),
    )


def record(path):
    """All filter calls made while decoding every stream of one PDF."""
    with Recorder() as recorder, open(path, "rb") as fp:
        try:
            document = PDFDocument(PDFParser(fp))
            objids = sorted({i for xref in document.xrefs for i in xref.get_objids()})
        except Exception:
            return list(recorder.cases)
        for objid in objids:
            try:
                obj = document.getobj(objid)
                if isinstance(obj, pdftypes.PDFStream):
                    obj.get_data()
            except Exception:
                continue
    return list(recorder.cases)


def pdf_paths(root):
    return sorted(pathlib.Path(root).rglob("*.pdf"))
