"""Runs pdfplumber's own table code and encodes inputs and results for diff_table.rs."""
import re
import struct
import subprocess
from types import SimpleNamespace

from pdfplumber import table as T
from pdfplumber import utils
from pdfplumber.container import Container
from pdfplumber.utils import geometry

LIMIT_FLOAT, LIMIT_INT = 1e300, 2**31


def num(x):
    if type(x) is int:
        return "i" + struct.pack(">d", float(x)).hex()
    return "f" + struct.pack(">d", x).hex()


def nums(xs):
    return " ".join(map(num, xs))


def listed(items):
    items = list(items)
    return " ".join([str(len(items)), *items])


def plain_sum(xs):
    """sum() as it was before CPython 3.12."""
    total = 0
    for x in xs:
        total = total + x
    return total


def unusual(x):
    """Values the port may refuse."""
    return not abs(x) <= (LIMIT_INT if type(x) is int else LIMIT_FLOAT)


def box(o):
    return [o["x0"], o["x1"], o["top"], o["bottom"]]


def numbers(o):
    points = [v for p in o.get("pts", []) for v in p]
    return box(o) + points + [o.get("width", 0), o.get("height", 0)]


def shape(o):
    return nums(box(o) + [o.get("width", 0), o.get("height", 0)])


def edge_token(e):
    return f"{e['orientation']} {e['object_type']} {e.get('_src', '-')} {shape(e)}"


def tag(edges):
    return [{**e, "_src": i} for i, e in enumerate(edges)]


def edges_out(edges):
    out = [f"E{len(edges)}"]
    for e in edges:
        length = e["height" if e["orientation"] == "v" else "width"]
        out.append(f"{e['orientation']} {e.get('_src', '-')} {nums(box(e) + [length])}")
    return " ".join(out)


def tables_out(tables):
    out = [f"T{len(tables)}"]
    for t in tables:
        out.append(f"t{len(t)}")
        out += map(nums, t)
    return " ".join(out)


def explicit_tokens(items, orientation):
    out = []
    for item in items or []:
        if isinstance(item, dict):
            edges = utils.obj_to_edges(item)
            out += [
                "e " + edge_token({**e, "object_type": "explicit"})
                for e in edges
                if e["orientation"] == orientation
            ]
        else:
            out.append("n " + num(item))
    return listed(out)


def find_case(edges, words, bbox, settings, compensated=True):
    """(input line, expected reply, may the port refuse it)"""
    s = T.TableSettings.resolve(dict(settings))
    known = [e for e in edges if e["orientation"]]
    line = " ".join(
        [
            "find",
            "1" if compensated else "0",
            s.vertical_strategy,
            s.horizontal_strategy,
            nums([s.snap_x_tolerance, s.snap_y_tolerance]),
            nums([s.join_x_tolerance, s.join_y_tolerance]),
            nums([s.edge_min_length, s.edge_min_length_prefilter]),
            f"{s.min_words_vertical} {s.min_words_horizontal}",
            nums([s.intersection_x_tolerance, s.intersection_y_tolerance]),
            listed(map(edge_token, known)),
            listed(nums(box(w)) for w in words),
            nums(bbox),
            explicit_tokens(s.explicit_vertical_lines, "v"),
            explicit_tokens(s.explicit_horizontal_lines, "h"),
        ]
    )
    page = SimpleNamespace(edges=edges, bbox=bbox, extract_words=lambda **_: words, chars=[])
    if not compensated:
        geometry.sum = plain_sum
    try:
        finder = T.TableFinder(page, s)
    except (AssertionError, TypeError) as error:
        expected = "!" + type(error).__name__
        finder = None
    finally:
        geometry.__dict__.pop("sum", None)
    if finder:
        index = {id(e): i for i, e in enumerate(finder.edges)}
        out = [edges_out(finder.edges), f"P{len(finder.intersections)}"]
        for point, hits in finder.intersections.items():
            out.append(nums(point))
            out += [str([index[id(e)] for e in hits[o]]) for o in "vh"]
        out.append(f"C{len(finder.cells)}")
        out += map(nums, finder.cells)
        out.append(tables_out([t.cells for t in finder.tables]))
        expected = " ".join(out)
    explicit = [
        v
        for item in (s.explicit_vertical_lines or []) + (s.explicit_horizontal_lines or [])
        for v in (numbers(item) if isinstance(item, dict) else [item])
    ]
    values = [v for o in [*known, *words] for v in numbers(o)] + explicit + list(bbox)
    return line, expected, any(map(unusual, values)), finder


def shapes_case(lines, rects, curves):
    container = Container.__new__(Container)
    type_ = type("C", (Container,), {"objects": dict(line=lines, rect=rects, curve=curves)})
    container = type_()
    points = (listed(nums(p) for p in c["pts"]) for c in curves)
    line = " ".join(
        ["shapes", listed(map(shape, lines)), listed(map(shape, rects)), listed(points)]
    )
    expected = edges_out([e for e in tag(container.edges) if e["orientation"]])
    return line, expected, False


def group_case(cells):
    return "group " + listed(map(nums, cells)), " " + tables_out(T.cells_to_tables(cells)), False


def groups_out(groups):
    out = []
    for g in groups:
        out += ["g", nums(g.bbox)]
        out += ["None" if c is None else nums(c) for c in g.cells]
    return " ".join(out)


def extract_case(cells, chars):
    chars = [{**c, "text": str(i)} for i, c in enumerate(chars)]
    table = T.Table(SimpleNamespace(chars=chars), cells)

    def text(inside, layout_width, layout_height, layout_bbox, layout):
        ids = ",".join(c["text"] for c in inside)
        return f"{ids} {nums([layout_width, layout_height])} {nums(layout_bbox)}"

    original, utils.extract_text = utils.extract_text, text
    try:
        rows = table.extract(layout=True)
    finally:
        utils.extract_text = original
    out = ["X", nums(table.bbox), groups_out(table.rows), "columns", groups_out(table.columns)]
    for row in rows:
        out += ["row", *(f"<{cell}>" for cell in row)]
    line = f"extract {listed(map(nums, cells))} {listed(nums(box(c)) for c in chars)}"
    return line, " ".join(out), False


def compare(exe, cases, label):
    """Returns (count, refused, failures, native nanoseconds)."""
    if not cases:
        return 0, 0, [], 0
    data = "\n".join(c[0] for c in cases) + "\n"
    run = subprocess.run([exe], input=data, capture_output=True, text=True)
    if run.returncode:
        return len(cases), 0, [f"{label}: crashed: {run.stderr[-400:]}"], 0
    replies = run.stdout.split("\n")[:-1]
    failures, refused, nanos = [], 0, 0
    if len(replies) != len(cases):
        failures.append(f"{label}: {len(replies)} replies for {len(cases)} cases")
    for i, (case, reply) in enumerate(zip(cases, replies)):
        reply, _, time = reply.partition("\t")
        nanos += int(time or 0)
        if reply.startswith("?") and case[2]:
            refused += 1
        elif re.sub(r"\s+", " ", reply) != re.sub(r"\s+", " ", case[1]):
            failures.append(f"{label} #{i}\n  in   {case[0][:600]}\n  want {case[1][:600]}\n  got  {reply[:600]}")
    return len(cases), refused, failures, nanos
