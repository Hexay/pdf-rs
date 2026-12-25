"""Case generators for analysis.py.

case      = (params, container)
params    = (line_overlap, char_margin, line_margin, word_margin, boxes_flow, detect_vertical, all_texts)
container = (bbox, items); item = ("C", bbox, text) | ("O",) | ("F", container)
"""

import math
import random

from paths import UPSTREAM
from pdfminer.converter import PDFPageAggregator
from pdfminer.layout import LTChar, LTFigure
from pdfminer.pdfinterp import PDFPageInterpreter, PDFResourceManager
from pdfminer.pdfpage import PDFPage

MAX_PAGES = 6
INF = float("inf")
DEFAULT = (0.5, 2.0, 0.5, 0.1, 0.5, False, False)
PDF_PARAMS = [
    DEFAULT,
    (0.5, 2.0, 0.5, 0.1, 0.5, True, True),
    (0.5, 2.0, 0.5, 0.1, None, True, True),
    (0.5, 2.0, 0.0, 0.1, -1.0, False, True),
    (0.1, 0.3, 0.01, 0, 1, True, False),
    (0, 50, 5, 0.5, 0, False, True),
]
SPACES = [" ", " ", "\t", "\u00a0", "\u3000", "\x1c", "\x1f", "\x85", "\u2028", "  "]
TEXTS = ["a", "b", "W", "", "\u200b", "fi", " x", "(cid:3)", "\U0001f600"]


def is_unsupported(case):
    params, container = case
    if any(math.isnan(p) or (isinstance(p, int) and abs(p) > 2**27) for p in params[:4]):
        return True
    if any(math.isfinite(p) and abs(p) > 1e100 for p in params[:4]):
        return True
    return _bad_container(container, params[6])


def _bad_container(container, all_texts):
    bbox, items = container
    if all_texts and any(_bad_container(i[1], True) for i in items if i[0] == "F"):
        return True
    chars = [i[1] for i in items if i[0] == "C"]
    if chars and not all(abs(v) <= 1e18 for v in bbox):
        return True
    return any(
        not all(abs(v) <= (2**24 if isinstance(v, int) else 1e18) for v in b)
        or b[0] > b[2]
        or b[1] > b[3]
        for b in chars
    )


def _text(r, space=0.12):
    return r.choice(SPACES) if r.random() < space else r.choice(TEXTS) if r.random() < 0.1 else "x"


def _char(r, x, y, w, h, space=0.12):
    return ("C", (x, y, x + w, y + h), _text(r, space))


def text_like(r):
    """Paragraphs in columns, with jitter and changing sizes."""
    items = []
    for _ in range(r.randint(1, 6)):
        x0, y = r.uniform(-20, 500), r.uniform(50, 820)
        size = r.choice([6, 8.5, 10, 12, 12.0, 20])
        for _ in range(r.randint(1, 8)):
            x = x0 + r.choice([0, 0, 0, 12, r.uniform(0, 80)])
            for _ in range(r.randint(1, 20)):
                w = size * r.choice([0.25, 0.5, 0.6, 1])
                items.append(_char(r, x, y + r.choice([0, 0, 0, size / 3]), w, size))
                x += w + r.choice([0, 0, 0, 0.05 * size, 0.3 * size, 3 * size])
            y -= size * r.choice([1.0, 1.2, 1.2, 1.5, 2])
        if r.random() < 0.3:
            items.append(("O",))
    return items


def vertical_text(r):
    items = []
    for _ in range(r.randint(1, 10)):
        x, y = r.uniform(0, 600), r.uniform(200, 800)
        size = r.choice([8, 10.0, 12.5])
        for _ in range(r.randint(1, 12)):
            items.append(_char(r, x, y, size, size))
            y -= size + r.choice([0, 0, 0.2, 4, 30])
    return items


def lattice(r):
    """Coarsely quantised rectangles: many ties, overlaps, zero sizes and shared edges."""
    step = r.choice([1, 5, 10, 25, 0.5, 12.5])
    span = r.choice([4, 10, 30, 60])
    as_int = isinstance(step, int) and r.random() < 0.3
    items = []
    for _ in range(r.randint(1, r.choice([6, 40, 120]))):
        x, y = (r.randint(-span // 3, span) * step for _ in range(2))
        w, h = (r.choice([0, 1, 1, 1, 2, 3, 8]) * step for _ in range(2))
        if not as_int:
            x, y, w, h = (v if r.random() < 0.05 else float(v) for v in (x, y, w, h))
        if r.random() < 0.1:
            x, y = -0.0 if x == 0 else x, -0.0 if y == 0 else y
        items.append(_char(r, x, y, w, h, space=0.05))
    return items


def scattered(r):
    """Isolated chars, so nearly every char becomes a box."""
    items = []
    quantum = r.choice([None, None, 20, 7])
    for _ in range(r.randint(2, r.choice([8, 40, 90]))):
        x, y = r.uniform(-60, 660), r.uniform(-60, 860)
        if quantum:
            x, y = x // quantum * quantum, y // quantum * quantum
        big = r.random() < 0.08
        w, h = (r.uniform(50, 500), r.uniform(50, 500)) if big else (r.uniform(1, 15), r.uniform(1, 15))
        items.append(_char(r, x, y, w, h, space=0.02))
        if r.random() < 0.05:
            items.append(("O",))
    return items


def fine_cells(r):
    """Coordinates around cell borders and zero, where int() and // round differently."""
    items = []
    for _ in range(r.randint(2, 40)):
        x, y = (r.choice([-50, 0, 50, 100, 150]) + r.choice([-1, -0.5, -1e-9, 0, 1e-9, 0.5, 1]) for _ in range(2))
        w, h = (r.choice([0.1, 0.5, 1, 10, 50, 100]) for _ in range(2))
        items.append(_char(r, x, y, w, h, space=0.02))
    return items


def huge(r):
    """Beyond utils.INF, at the int limit, and across the cutoffs for Unsupported."""
    pick = lambda: r.choice([2.0**31, 3e9, -3e9, 1e12, -1e17, 1e18, 2**24, -(2**24), 2**24 + 1, 5.0, 0, 100, 1e-300, 2147483647.0])
    items = []
    for _ in range(r.randint(1, 8)):
        (x0, x1), (y0, y1) = sorted((pick(), pick())), sorted((pick(), pick()))
        items.append(("C", (x0, y0, x1, y1), _text(r)))
    return items


def malformed(r):
    items = r.choice([lattice, scattered])(r)
    bad = r.choice([math.nan, INF, -INF, 1e300, 2**40, "swap"])
    k = r.randrange(len(items))
    box = list(items[k][1]) if items[k][0] == "C" else [0, 0, 1, 1]
    if bad == "swap":
        box = [box[2] + 1, box[1], box[0], box[3]]
    else:
        box[r.randrange(4)] = bad
    items[k] = ("C", tuple(box), "x")
    return items


GENERATORS = [text_like] * 4 + [vertical_text] * 2 + [lattice] * 4 + [scattered] * 5 + [fine_cells] * 2 + [huge, malformed]
BBOXES = [
    (0, 0, 612, 792),
    (0, 0, 595.276, 841.89),
    (0.0, 0.0, 200.0, 200.0),
    (-100, -100, 300, 300),
    (30.5, 40.25, 500, 700),
    (0, 0, 0, 0),
    (0, 0, 40, 10),
    (300, 300, 100, 100),
    (0, 0, 1e6, 1e6),
]


def random_params(r):
    if r.random() < 0.35:
        return DEFAULT
    wild = [0, 0.0, 1, 5, -0.5, 1e-9, 1000, 1e9, INF, -INF]
    tame = lambda *values: r.choice(values) if r.random() < 0.85 else r.choice(wild)
    params = (
        tame(0.5, 0.5, 0.1, 0.9),
        tame(2.0, 2.0, 0.5, 5, 0.1),
        tame(0.5, 0.5, 0.1, 1, 2.5),
        tame(0.1, 0.1, 0, 0.5),
        r.choice([0.5, 0.5, None, None, 0, 1, -1, 1.0, -1.0, r.uniform(-1, 1)]),
        r.random() < 0.6,
        r.random() < 0.5,
    )
    if r.random() < 0.01:
        params = (math.nan, *params[1:])
    if r.random() < 0.01:
        params = (params[0], 2**28, *params[2:])
    return params


def random_container(r, depth=0):
    # huge() would make the original walk an astronomic grid on a large page.
    items = r.choice(GENERATORS)(r) if r.random() > 0.02 else []
    if depth < 3 and r.random() < (0.1 if depth == 0 else 0.4):
        for _ in range(r.randint(1, 2)):
            items.insert(r.randint(0, len(items)), ("F", random_container(r, depth + 1)))
    extent = max((abs(v) for i in items if i[0] == "C" for v in i[1]), default=0)
    bbox = r.choice(BBOXES[:2] if r.random() < 0.6 else BBOXES[:-1] if extent > 2000 else BBOXES)
    return (bbox, items)


def random_case(seed):
    r = random.Random(seed)
    params = random_params(r)
    if params[2] in (INF, 1e9, 1000):
        # Such line margins search the whole page for every line; keep the page small.
        bbox, items = random_container(r, 3)
        return (params, (bbox if bbox[2] < 1e4 else BBOXES[0], items))
    return (params, random_container(r))


BIG_KINDS = 5
BLOCKED = 3  # quartic in the original; keep it small


def big_case(kind, count):
    """`count` isolated chars arranged to stress group_textboxes."""
    r = random.Random(kind)
    kind %= BIG_KINDS
    items = []
    size = 15 * math.sqrt(count)
    for n in range(count):
        if kind == 0:
            x, y, w, h = r.uniform(0, size), r.uniform(0, size), 5.0, 5.0
        elif kind == 1:  # one long chain
            x, y, w, h = 1.05**min(n, 300) + 40 * n, 10.0 * (n % 2) * n, 4.0, 4.0
        elif kind == 2:  # a table: equal distances everywhere
            side = math.isqrt(count) + 1
            x, y, w, h = n % side * 30.0, n // side * 30.0, 5.0, 5.0
        elif kind == 3:  # everything blocked by overlapping boxes
            x, y, w, h = r.uniform(0, 100), r.uniform(0, 100), r.uniform(100, 400), r.uniform(100, 400)
        else:  # growing gaps: every merge nests the previous group
            x = y = 1.03 ** min(n, 1300)
            w = h = 0.01 * x
        items.append(("C", (x, y, x + w, y + h), "x"))
    extent = max(max(i[1][2:]) for i in items)
    params = (0.5, 0.0, 0.0, 0.1, 0.5, False, False)
    # A larger page makes the original walk thousands of grid cells per pair.
    side = min(extent + 10, 1000.0)
    return (params, ((0, 0, side, side), items))


def pdf_paths():
    return sorted(str(p) for p in UPSTREAM.rglob("*.pdf"))


def pdf_pages(path):
    """LTPages without layout analysis; stops where the original fails."""
    pages = []
    try:
        with open(path, "rb") as f:
            manager = PDFResourceManager()
            device = PDFPageAggregator(manager, laparams=None)
            interpreter = PDFPageInterpreter(manager, device)
            for page in PDFPage.get_pages(f, maxpages=MAX_PAGES):
                interpreter.process_page(page)
                pages.append(device.get_result())
    except Exception:
        pass
    return pages


def mark_positions(container):
    for n, o in enumerate(container):
        o.position = n
        if isinstance(o, LTFigure):
            mark_positions(o)


def export(container):
    items = []
    for o in container:
        if isinstance(o, LTChar):
            items.append(("C", o.bbox, o.get_text()))
        elif isinstance(o, LTFigure):
            items.append(("F", export(o)))
        else:
            items.append(("O",))
    return (container.bbox, items)
