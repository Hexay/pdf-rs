"""CCITT group 4 streams, correct and not."""

from inputs_common import mutate, pack
from pdfminer.ccitt import CCITTG4Parser


def words(trie, prefix=""):
    for bit in (0, 1):
        if isinstance(trie[bit], list):
            yield from words(trie[bit], prefix + str(bit))
        elif trie[bit] is not None:
            yield trie[bit], prefix + str(bit)


MODE, WHITE, BLACK, UNCOMPRESSED = (
    dict(words(getattr(CCITTG4Parser, n))) for n in ("MODE", "WHITE", "BLACK", "UNCOMPRESSED")
)


def run_code(rng, table, width):
    make_up = ""
    if rng.random() < 0.1:
        make_up = "".join(table[rng.randrange(1, 41) * 64] for _ in range(rng.randrange(1, 3)))
    return make_up + table[rng.randrange(min(64, max(1, width)))]


def ccitt_bits(rng, width):
    out = []
    weights = {0: 8, 1: 3, -1: 3, 2: 1, -2: 1, 3: 1, -3: 1, "h": 6, "p": 3, "u": 0.4, "e": 0.02}
    for mode in rng.choices(list(weights), list(weights.values()), k=rng.randrange(150)):
        out.append(MODE[mode])
        if mode == "h":
            tables = [WHITE, BLACK] if rng.random() < 0.5 else [BLACK, WHITE]
            out += [run_code(rng, table, width) for table in tables]
        elif mode == "u":
            plain = [w for v, w in UNCOMPRESSED.items() if v[0] != "T"]
            ending = [w for v, w in UNCOMPRESSED.items() if v[0] == "T"]
            out += rng.choices(plain, k=rng.randrange(6)) + [rng.choice(ending)]
    return "".join(out)


def g4_encode(rng, width, height, aligned):
    """A correct T.6 encoding of a random picture; the color table mix-up never occurs."""
    reference, out = [1] * width, []

    def change(line, at, color):
        while at < width and not (line[at] != color and (line[at - 1] if at else 1) == color):
            at += 1
        return at

    def run(table, length):
        text = ""
        while length >= 2560:
            text, length = text + table[2560], length - 2560
        return text + (table[length // 64 * 64] if length >= 64 else "") + table[length % 64]

    for _ in range(height):
        line = list(reference)
        for _ in range(rng.randrange(4)):
            at = rng.randrange(width)
            line[at : at + rng.randrange(1, 30)] = [rng.randrange(2)] * len(line[at : at + 9])
        line = (line + [1] * width)[:width]
        a0, color, bits = -1, 1, ""
        while a0 < width:
            a1 = next((x for x in range(max(a0, 0), width) if line[x] != color), width)
            b1 = change(reference, a0 + 1, color)
            b2 = next((x for x in range(b1, width) if reference[x] == color), width)
            if b2 < a1:
                bits, a0 = bits + MODE["p"], b2
            elif abs(a1 - b1) <= 3:
                bits, a0, color = bits + MODE[a1 - b1], a1, 1 - color
            else:
                a2 = next((x for x in range(a1, width) if line[x] == color), width)
                first, second = (WHITE, BLACK) if color else (BLACK, WHITE)
                start = max(a0, 0)
                bits += MODE["h"] + run(first, a1 - start) + run(second, a2 - a1)
                a0 = a2
        out.append(bits.ljust(-(-len(bits) // 8) * 8, "0") if aligned else bits)
        reference = line
    return pack("".join(out) + rng.choice(["", MODE["e"]]))


def ccitt_case(rng):
    width = rng.choice([rng.randrange(1, 12), rng.randrange(1, 200), 1728, 64, 8, 0, -3])
    aligned = rng.randrange(2)
    kind = rng.random()
    if kind < 0.1:
        data = rng.randbytes(rng.randrange(60))
    elif kind < 0.55 and width > 0:
        data = g4_encode(rng, width, rng.randrange(1, 12), aligned)
        data = mutate(rng, data) if rng.random() < 0.3 else data
    else:
        data = pack(ccitt_bits(rng, width))
    k = rng.choice([0, 1, -2]) if rng.random() < 0.02 else -1
    return ("ccitt", (k, width, aligned, rng.randrange(2)), data)
