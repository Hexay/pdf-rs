"""Builds /Encrypt dictionaries and encrypts data, using the original's own key derivation."""

from hashlib import md5
from struct import pack

from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from pdfminer.arcfour import Arcfour
from pdfminer.pdfdocument import (
    PDFStandardSecurityHandler,
    PDFStandardSecurityHandlerV4,
    PDFStandardSecurityHandlerV5,
)

PADDING = PDFStandardSecurityHandler.PASSWORD_PADDING


def aes_encrypt(key, iv, data):
    return Cipher(algorithms.AES(key), modes.CBC(iv)).encryptor().update(data)


class Encryption:
    def __init__(self, rng, v, r, method, user, owner):
        self.method, self.v, self.r = method, v, r
        cls = {4: PDFStandardSecurityHandlerV4, 5: PDFStandardSecurityHandlerV5}.get(v, PDFStandardSecurityHandler)
        self.h = h = object.__new__(cls)
        self.docid = rng.choice([rng.randbytes(16), rng.randbytes(16), b""])
        self.p = rng.choice([-44, -1, -3904, 4, 16, 2**31 - 1, -(2**31)])
        self.length = 128 if v == 4 else rng.choice([40, 128, 64, 56, 128]) if r > 2 else 40
        h.docid, h.r, h.length = [self.docid], r, self.length
        h.p = self.p if self.p > 0 else self.p + 2**32
        h.encrypt_metadata = self.encrypt_metadata = rng.random() < 0.7
        if v == 5:
            self.init_modern(rng, user, owner)
        else:
            self.init_legacy(user, owner)

    def init_legacy(self, user, owner):
        h = self.h
        user, owner = (x.encode("latin1") for x in (user, owner))
        key = md5((owner + PADDING)[:32])
        if self.r >= 3:
            for _ in range(50):
                key = md5(key.digest())
        key = key.digest()[: self.length // 8 if self.r >= 3 else 5]
        h.o = (user + PADDING)[:32]
        for i in range(20 if self.r >= 3 else 1):
            h.o = Arcfour(bytes(c ^ i for c in key)).encrypt(h.o)
        h.key = h.compute_encryption_key(user)
        h.u = h.compute_u(h.key)
        self.extra = b""

    def init_modern(self, rng, user, owner):
        h = self.h
        h.key = rng.randbytes(32)
        user, owner = (h._normalize_password(x) for x in (user, owner))
        salts = rng.randbytes(32)
        h.u = h._password_hash(user, salts[:8]) + salts[:16]
        h.o = h._password_hash(owner, salts[16:24], h.u) + salts[16:]
        ue = aes_encrypt(h._password_hash(user, salts[8:16]), bytes(16), h.key)
        oe = aes_encrypt(h._password_hash(owner, salts[24:], h.u), bytes(16), h.key)
        self.extra = b"/UE <%s> /OE <%s>" % (ue.hex().encode(), oe.hex().encode())

    def encrypt(self, rng, objid, data):
        if self.method == b"Identity":
            return data
        if self.method in (b"V2", None):
            return self.h.decrypt_rc4(objid, 0, data)
        if self.method == b"AESV2":
            key = md5(self.h.key + pack("<L", objid)[:3] + b"\0\0sAlT").digest()
        else:
            key = self.h.key
        pad = 16 - len(data) % 16
        tail = bytes([pad]) * pad if rng.random() > 0.05 else bytes(pad)
        iv = rng.randbytes(16)
        out = iv + aes_encrypt(key, iv, data + tail)
        return out if rng.random() > 0.03 else out[: rng.randrange(len(out))]

    def trailer(self, rng, out, offsets, objid):
        hexed = lambda b: b"<" + b.hex().encode() + b">"
        u = self.h.u if rng.random() > 0.05 else self.h.u[:16]
        body = b"<</Filter /Standard /V %d /R %d /P %d /O %s /U %s %s" % (self.v, self.r, self.p, hexed(self.h.o), hexed(u), self.extra)
        if self.length != 40 or rng.random() < 0.5:
            body += b"/Length %d" % self.length
        if self.v >= 4:
            name = b"Identity" if self.method == b"Identity" else b"StdCF"
            body += b"/StmF /%s /StrF /%s /EncryptMetadata %s" % (name, name, b"true" if self.encrypt_metadata else b"false")
            body += b"/CF <<" + (b"/StdCF <</CFM /%s>>" % self.method if name == b"StdCF" else b"") + b">>"
        body += b">>"
        if rng.random() < 0.05:
            body = body.replace(rng.choice([b"/R 3", b"/V 4", b"/P ", b"/CFM", b"/StmF /StdCF"]), b"/Q 9 ")
        if rng.random() < 0.6:
            offsets[objid] = len(out)
            out += b"%d 0 obj\n" % objid + body + b"\nendobj\n"
            body = b"%d 0 R" % objid
        ids = b"[%s %s]" % (hexed(self.docid), hexed(self.docid))
        # No /ID counts as an empty one.
        return {"Encrypt": body, "ID": None if not self.docid and rng.random() < 0.5 else ids}


def make_encryption(rng):
    v, r, method = rng.choice(
        [(1, 2, None), (2, 3, None), (1, 3, None), (4, 4, b"V2"), (4, 4, b"AESV2"), (4, 4, b"Identity"),
         (5, 5, b"AESV3"), (5, 6, b"AESV3"), (5, 6, b"AESV3")]
    )  # fmt: skip
    words = ["", "foo", "p\xe4ss w\xf6rd", "x" * 40, "a\xadb\xbd\xaa", "y" * 130, "caf\xe9 \xb5"]
    user, owner = rng.choice(words), rng.choice(words)
    password = rng.choice([user, user, user, owner, owner, "wrong", "\u20ac", "tab\t"] if user or rng.random() < 0.5 else [""])
    return Encryption(rng, v, r, method, user, owner), password
