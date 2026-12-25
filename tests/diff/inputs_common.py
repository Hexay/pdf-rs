"""Helpers shared by the input generators of filters.py."""


def mutate(rng, data):
    """One random corruption, biased towards the end where the zlib rules are subtle."""
    data = bytearray(data)
    size = len(data)
    near_end = max(0, size - rng.choice([1, 4, 8, 16]))
    kind = rng.randrange(7)
    if kind == 0 or not size:
        data += rng.randbytes(rng.randrange(1, 12))
    elif kind == 1:
        del data[rng.randrange(size) :]
    elif kind == 2:
        del data[near_end:]
    elif kind == 3:
        data[rng.randrange(size)] ^= 1 << rng.randrange(8)
    elif kind == 4:
        data[rng.randrange(near_end, size)] = rng.randrange(256)
    elif kind == 5:
        del data[rng.randrange(size) :]
        data += rng.randbytes(rng.randrange(1, 5))
    else:
        data[rng.randrange(min(size, 64))] = rng.randrange(256)
    return bytes(data)


def text(rng, limit=3000):
    """Data with varied compressibility."""
    size = rng.choice([0, 1, 2, 3, 5, rng.randrange(40), rng.randrange(limit)])
    alphabet = rng.randbytes(rng.choice([1, 2, 4, 16, 200]))
    data = bytes(rng.choices(alphabet, k=size))
    if rng.random() < 0.3 and size:
        data = (data[: rng.randrange(1, 60)] * size)[:size]
    return data


def pack(bits):
    return bytes(int(bits[i : i + 8].ljust(8, "0"), 2) for i in range(0, len(bits), 8))
