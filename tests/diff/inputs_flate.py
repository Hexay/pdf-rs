"""Damaged and odd zlib streams."""

import zlib

from inputs_common import mutate, text


class Bits:
    def __init__(self):
        self.value = self.count = 0

    def lsb(self, value, count):
        self.value |= value << self.count
        self.count += count

    def bytes(self):
        return self.value.to_bytes((self.count + 7) // 8, "little")


def dynamic_block(rng):
    """A dynamic Huffman block whose code sets may be incomplete, oversubscribed or empty."""
    bits = Bits()
    bits.lsb(rng.randrange(2) | 2 << 1, 3)
    hlit, hdist, hclen = rng.randrange(32), rng.choice([0, 1, 5, 29, 30, 31]), rng.randrange(16)
    bits.lsb(hlit, 5), bits.lsb(hdist, 5), bits.lsb(hclen, 4)
    # Length codes 0..7 with a complete 3-bit code: order 16 17 18 0 8 7 9 6 10 5 11 4 12 3 ...
    symbols = rng.sample([0, 8, 7, 9, 6, 1, 2, 5, 4, 3], 7) + [18]
    order = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]
    if rng.random() < 0.2:
        for _ in range(hclen + 4):
            bits.lsb(rng.choice([0, 0, 1, 2, 3, 3, 7]), 3)
    else:
        for symbol in order[: hclen + 4]:
            bits.lsb(3 if symbol in symbols else 0, 3)
    return bits


def code_lengths(rng, symbols, size):
    """Lengths of a random complete code over `symbols`, now and then spoiled a little."""
    leaves = [0]
    while len(leaves) < len(symbols):
        candidates = [i for i, n in enumerate(leaves) if n < 15]
        deepest = max(candidates, key=leaves.__getitem__)
        at = deepest if rng.random() < 0.2 else rng.choice(candidates)
        leaves[at] += 1
        leaves.append(leaves[at])
    lengths = [0] * size
    for symbol, length in zip(symbols, leaves):
        lengths[symbol] = max(length, 1)
    if rng.random() < 0.15:
        lengths[rng.randrange(size)] = rng.randrange(16)
    return lengths


def wide_block(rng):
    """History from a stored block, then random bits under two (nearly) complete codes."""
    history = rng.randbytes(rng.choice([0, 50, 3000]))
    bits = Bits()
    bits.lsb(0, 8)
    bits.lsb(len(history) | (len(history) ^ 0xFFFF) << 16, 32)
    bits.lsb(int.from_bytes(history, "little"), 8 * len(history))
    nlit, ndist = rng.randrange(257, 287), rng.randrange(1, 31)
    literals = rng.sample(range(256), rng.randrange(256))
    literals += rng.sample(range(257, nlit), rng.randrange(nlit - 256))
    if rng.random() < 0.97:
        literals.append(256)
    rng.shuffle(literals)
    distances = rng.sample(range(ndist), rng.choice([1, ndist, rng.randrange(ndist + 1)]))
    bits.lsb(rng.randrange(2) | 2 << 1, 3)
    bits.lsb(nlit - 257 | (ndist - 1) << 5 | 15 << 10, 14)
    for symbol in [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]:
        bits.lsb(4 if symbol < 16 else 0, 3)
    lengths = code_lengths(rng, literals, nlit)
    lengths += code_lengths(rng, distances, ndist) if distances else [0] * ndist
    for length in lengths:
        bits.lsb(int(f"{length:04b}"[::-1], 2), 4)
    count = rng.randrange(1, 4000)
    bits.lsb(rng.getrandbits(count), count)
    return bits


def random_deflate(rng):
    header = rng.choice([b"\x78\x9c", b"\x78\x01", b"\x08\x1d", b"\x78\xda"])
    kind = rng.randrange(4)
    if kind == 3:
        return header + wide_block(rng).bytes()
    if kind == 0:
        bits = dynamic_block(rng)
        count = rng.randrange(1, 4000)
        bits.lsb(rng.getrandbits(count), count)
        return header + bits.bytes()
    body = bytearray(rng.randbytes(rng.randrange(1, 200)))
    if kind == 1:  # fixed Huffman
        body[0] = body[0] & 0xF8 | 2 | rng.randrange(2)
    else:  # stored
        size = rng.randrange(0, 60)
        head = size.to_bytes(2, "little") + (size ^ 0xFFFF).to_bytes(2, "little")
        body = bytes([rng.randrange(2)]) + head + bytes(body)
    return header + bytes(body)


def error_index(data):
    decoder = zlib.decompressobj()
    for i in range(len(data)):
        try:
            decoder.decompress(data[i : i + 1])
        except zlib.error:
            return i
    return None


def compressed(rng):
    raw = text(rng, 40000 if rng.random() < 0.05 else 3000)
    wbits = rng.randrange(9, 16)
    strategy = rng.choice([zlib.Z_DEFAULT_STRATEGY, zlib.Z_FIXED, zlib.Z_HUFFMAN_ONLY, zlib.Z_RLE])
    dictionary = {"zdict": rng.randbytes(20)} if rng.random() < 0.05 else {}
    encoder = zlib.compressobj(
        rng.randrange(10), zlib.DEFLATED, wbits, rng.randrange(1, 10), strategy, **dictionary
    )
    out = b""
    for start in range(0, len(raw), 1000):
        out += encoder.compress(raw[start : start + 1000])
        if rng.random() < 0.2:
            out += encoder.flush(rng.choice([zlib.Z_SYNC_FLUSH, zlib.Z_FULL_FLUSH, zlib.Z_BLOCK]))
    return out + encoder.flush()


def small_window_header(rng, data):
    """Declares a smaller window than the distances need; zlib does not mind."""
    cmf = rng.randrange(8) << 4 | 8
    return bytes([cmf, (31 - cmf * 256 % 31) % 31]) + data[2:]


def cut_at_error(rng, data):
    index = error_index(data)
    return data if index is None else data[: index + rng.randrange(1, 7)]


def flate_case(rng):
    data = random_deflate(rng) if rng.random() < 0.4 else compressed(rng)
    if rng.random() < 0.1:
        data = small_window_header(rng, data)
    for _ in range(rng.choice([0, 1, 1, 1, 2])):
        data = mutate(rng, data)
    if rng.random() < 0.5:
        data = cut_at_error(rng, data)
    return ("flate", (), data)
