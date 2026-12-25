"""Seeded inputs for plumbertext.py: option combinations and synthetic chars."""
import math

DIRS = ["ttb", "btt", "ltr", "rtl"]
VERTICAL, HORIZONTAL = DIRS[:2], DIRS[2:]
LIGATURES = "\ufb00\ufb01\ufb02\ufb03\ufb04\ufb05\ufb06"
TEXTS = (
    list("abcdetheTHE019")
    + [" "] * 6
    + list(".,-!()[]_'")
    + ["", "fi", "ab", "the", "a b", "  ", " a", "\n", "a\n", "(cid:12)", ".,", "\t", "\xa0"]
    + ["\x1c", "\x1f", "\x85", "\u200b", "\u2028", "\u3000", "\u0301", "\u6f22", "\U0001f600"]
    + list(LIGATURES)
    + ["\ufb01\ufb02", "\ufb07", "\ufb13"]
)
PUNCTUATION = [False] * 6 + [True] * 3 + ["", "abc", ".,", "the", "\ufb01", "\xe9\u20ac\u6f22", " "]
TOLERANCES = [3] * 4 + [0, 0.0, 1, 1.5, 2.5, 5, 10, 60, -1, -0.5, 1e-9]


def pair(rng):
    first, second = rng.choice(VERTICAL), rng.choice(HORIZONTAL)
    return (first, second) if rng.random() < 0.7 else (second, first)


def maybe(rng, chance, options, key, make):
    if rng.random() < chance:
        options[key] = make()


def word_kwargs(rng):
    """WordExtractor kwargs; absent keys test the original's defaults."""
    k = {}
    maybe(rng, 0.5, k, "x_tolerance", lambda: rng.choice(TOLERANCES))
    maybe(rng, 0.5, k, "y_tolerance", lambda: rng.choice(TOLERANCES))
    ratios = [None, 0, 0.1, 0.15, 0.5, 1, 1.25, 2, -0.1]
    maybe(rng, 0.3, k, "x_tolerance_ratio", lambda: rng.choice(ratios))
    maybe(rng, 0.3, k, "y_tolerance_ratio", lambda: rng.choice(ratios))
    for key, chance in [("keep_blank_chars", 0.4), ("use_text_flow", 0.3)]:
        maybe(rng, chance, k, key, lambda: True)
    for key in ["vertical_ttb", "horizontal_ltr"]:
        maybe(rng, 0.15, k, key, lambda: False)
    if rng.random() < 0.5:
        k["line_dir"], k["char_dir"] = pair(rng)
    if rng.random() < 0.3:
        k["line_dir_rotated"], k["char_dir_rotated"] = pair(rng)
    attrs = [["fontname"], ["size"], ["fontname", "size"], []]
    maybe(rng, 0.4, k, "extra_attrs", lambda: rng.choice(attrs))
    maybe(rng, 0.6, k, "split_at_punctuation", lambda: rng.choice(PUNCTUATION))
    maybe(rng, 0.4, k, "expand_ligatures", lambda: rng.random() < 0.5)
    return k


def map_kwargs(rng, width, height):
    """The to_textmap kwargs that WordExtractor does not share."""
    k = {}
    if rng.random() < 0.4:
        k["line_dir_render"], k["char_dir_render"] = pair(rng)
    if rng.random() < 0.3:
        return k
    k["layout"] = True
    for name, extent in [("width", width), ("height", height)]:
        roll = rng.random()
        if roll < 0.6:
            k[f"layout_{name}"] = extent
        elif roll < 0.8:
            k[f"layout_{name}_chars"] = rng.choice([0, 1, 7, 80, 130, -3])
        elif roll < 0.83:
            k[f"layout_{name}"], k[f"layout_{name}_chars"] = extent, 10
    maybe(rng, 0.5, k, "layout_bbox", lambda: (0, 0, width, height))
    maybe(rng, 0.1, k, "layout_bbox", lambda: (rng.uniform(-50, 50), 3, 100.5, rng.randint(1, 900)))
    densities = [1, 2, 3.5, 7.25, 10, 13, 40.0, -5]
    maybe(rng, 0.4, k, "x_density", lambda: rng.choice(densities))
    maybe(rng, 0.4, k, "y_density", lambda: rng.choice(densities))
    maybe(rng, 0.02, k, "y_density", lambda: rng.choice([0, 0.0]))
    maybe(rng, 0.3, k, "x_shift", lambda: rng.choice([0, 5, -12.5, 100, 30.25]))
    maybe(rng, 0.3, k, "y_shift", lambda: rng.choice([0, 5, -12.5, 100, 30.25]))
    return k


def number(rng, style, value):
    """An int, a float, or a float that ties with ints and half steps."""
    if style == "mixed":
        style = rng.choice(["int", "half", "float"])
    if style == "int":
        return round(value)
    if style == "half":
        return rng.choice([-0.0, 0.0]) if abs(value) < 0.4 else round(value * 2) / 2
    return value


def random_chars(rng, count, wild=False):
    """Text lines with jitter, overlaps, duplicates, rotation and mixed number types."""
    style = rng.choice(["int", "half", "float", "mixed"])
    jitter = rng.choice([0, 0, 0.3, 2, 6])
    line_height, step = rng.choice([4, 11.7, 20]), rng.choice([3, 5.3, 9])
    rotated, repeat = rng.choice([0, 0, 0.1, 0.5]), rng.choice([0, 0.05, 0.3])
    wrap = rng.choice([4, 15, 40])
    offset = rng.choice([0, 0, -40, 1000.125])
    upright, chars = True, []
    for i in range(count):
        if chars and rng.random() < repeat:
            chars.append(dict(rng.choice(chars)))
            continue
        if rng.random() < rotated:
            upright = not upright
        size = number(rng, style, rng.choice([8, 10.02, 12.5]))
        along = (i % wrap) * step + rng.uniform(-jitter, jitter) + rng.choice([0, 0, 0, 4])
        across = (i // wrap) * line_height + rng.uniform(-jitter, jitter)
        x, y = (along, across) if upright else (across, along)
        x0, top = number(rng, style, x), number(rng, style, y)
        x1, bottom = x0 + number(rng, style, step), top + size
        if rng.random() < 0.02:
            x0, x1 = x1, x0
        chars.append(
            {
                "text": rng.choice(TEXTS),
                "x0": x0,
                "x1": x1,
                "top": top,
                "bottom": bottom,
                "doctop": top + offset,
                "width": x1 - x0,
                "height": bottom - top,
                "size": size,
                "upright": upright,
                "fontname": rng.choice(["A", "A", "A", "B"]),
            }
        )
    if wild:
        for _ in range(rng.randint(1, 3)):
            keys = ["x0", "x1", "top", "bottom", "doctop", "size", "height"]
            values = [math.nan, math.inf, -math.inf, 1e308, -1e308, 1e17, 2**60, 2**52 + 1, 5e-324]
            rng.choice(chars)[rng.choice(keys)] = rng.choice(values)
    if rng.random() < 0.3:
        rng.shuffle(chars)
    return chars
