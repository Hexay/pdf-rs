"""ASCII, run length, LZW and predictor inputs."""

import base64

from inputs_common import mutate, pack, text

SPACES = [b" ", b"\t", b"\n", b"\r", b"\x0b", b"\x0c", b"\r\n", b"\x00", b"\x1c", b"\x85"]


def sprinkle(rng, data, extra, count):
    data = bytearray(data)
    for _ in range(count):
        at = rng.randrange(len(data) + 1)
        data[at:at] = rng.choice(extra)
    return bytes(data)


def ascii85_case(rng):
    data = base64.a85encode(text(rng, 200), wrapcol=rng.choice([0, 0, 40]))
    if rng.random() < 0.15:
        data = bytes(rng.choices(range(30, 124), k=rng.randrange(30)))
    data = sprinkle(rng, data, SPACES[:5] + [b"z"], rng.choice([0, 0, 1, 3]))
    space = lambda: b"".join(rng.choices(SPACES[:7], k=rng.choice([0, 0, 1, 2])))
    data = space() + rng.choice([b"", b"", b"<~", b"~", b"<", b"< ~", b"~<"]) + space() + data
    data += space() + rng.choice([b"", b"~>", b"~>", b"~", b"~ >", b">", b"~~>", b"~>>"]) + space()
    if rng.random() < 0.2:
        data = sprinkle(rng, data, SPACES + [b"~", b">", b"v", b"y"], 1)
    return ("ascii85", (), data)


def asciihex_case(rng):
    data = text(rng, 200).hex().encode()
    if rng.random() < 0.5:
        data = data.upper()
    data = sprinkle(rng, data, SPACES[:7], rng.randrange(5))
    data = data[: rng.randrange(len(data) + 1)] if rng.random() < 0.4 else data
    data += rng.choice([b"", b">", b">", b" > ", b">41", b">zz", b"0>"])
    if rng.random() < 0.2:
        data = sprinkle(rng, data, SPACES + [b"g", b">", b"@", b"`"], 1)
    return ("asciihex", (), data)


def runlength_case(rng):
    out = b""
    for _ in range(rng.randrange(12)):
        n = rng.randrange(256)
        out += bytes([n]) + rng.randbytes(n + 1 if n < 128 else int(n > 128))
    if rng.random() < 0.6:
        out += b"\x80" + rng.randbytes(rng.randrange(3))
    return ("runlength", (), mutate(rng, out) if rng.random() < 0.4 else out)


def lzw_encode(rng, data, early):
    """Encoder with random clears; `early` False gives streams that desynchronise."""
    width, codes, prefix = 9, {}, b""
    stream = []

    def emit(code):
        stream.append(f"{code:0{width}b}")

    def reset():
        codes.clear()
        codes.update({bytes([i]): i for i in range(256)})

    if rng.random() < 0.95:
        emit(256)
    reset()
    size = 258
    for byte in data:
        candidate = prefix + bytes([byte])
        if candidate in codes:
            prefix = candidate
            continue
        emit(codes[prefix])
        codes[candidate] = size
        size += 1
        width = max(9, min(12, (size - (0 if early else 1)).bit_length()))
        prefix = bytes([byte])
        if size >= 4094 and rng.random() < 0.9 or rng.random() < 0.001:
            emit(codes[prefix])
            emit(256)
            reset()
            size, width, prefix = 258, 9, b""
    if prefix:
        emit(codes[prefix])
    if rng.random() < 0.8:
        emit(257)
    return pack("".join(stream))


def lzw_case(rng):
    if rng.random() < 0.15:
        return ("lzw", (), b"\x80" + rng.randbytes(rng.randrange(300)))
    data = lzw_encode(rng, text(rng, 20000 if rng.random() < 0.1 else 3000), rng.random() < 0.9)
    return ("lzw", (), mutate(rng, data) if rng.random() < 0.5 else data)


def predictor_case(rng):
    # Nothing around 2**31: the original would fill the memory with a list of that length.
    odd = [0, -1, -2, 9, 2**62, -(2**63)]
    columns = rng.choice([1, 2, 3, 5, 8, 17, rng.randrange(1, 60)])
    colors = rng.choice([1, 1, 1, 2, 3, 4])
    if rng.random() < 0.1:
        columns = rng.choice(odd)
    if rng.random() < 0.1:
        colors = rng.choice(odd)
    rows = rng.randrange(8)
    if rng.random() < 0.3:
        size = columns * colors * rows if abs(columns * colors) < 1000 else 20
        size += rng.choice([0, 0, 0, 1, -1])
        bpc = 8 if rng.random() < 0.95 else rng.choice([1, 2, 4, 16])
        return ("tiff", (colors, columns, bpc), rng.randbytes(max(size, 0)))
    bpc = rng.choice([8, 8, 8, 8, 1, 1, 0, 2, 4, 16] if rng.random() < 0.3 else [8, 8, 1])
    nbytes = colors * columns * bpc // 8
    filters = rng.choice([[0, 1, 2, 3, 4], [2], [0, 2], [1, 3, 4], [0, 1, 2, 3, 4, 5]])
    if not 0 <= nbytes < 1000:
        nbytes = 7
    data = b"".join(
        bytes([rng.choice(filters)]) + rng.randbytes(nbytes) for _ in range(rows)
    )
    if rng.random() < 0.3:
        data = data[: rng.randrange(len(data) + 1)]
    return ("png", (colors, columns, bpc), data)
