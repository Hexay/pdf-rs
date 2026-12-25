"""The random pdfplumber calls of pyplumber.py, and results in a form that compares exactly."""

import random
import re
import traceback
import warnings
from typing import Any

import pdfplumber
from pdfminer.pdftypes import PDFObjRef, PDFStream
from pdfminer.psparser import PSKeyword, PSLiteral

FLOATS = [0, 0.0, 1, 1.5, 2, 3, 3.0, 5, 7.25, 10, 0.1, 25]
DIRS = ["ttb", "btt", "ltr", "rtl"]


def canon(v: Any, depth: int = 0) -> Any:
    kind = type(v)
    if kind in (int, bool, bytes, type(None)):
        return v
    if kind is str:
        # Inline images, and their figures, are named after a memory address.
        return re.sub(r"^\d{12,}$|(?<=^<LTFigure\()\d{12,}|(?<=^<LTImage\()\d{12,}", "@", v)
    if kind is float:
        return ("f", v.hex())
    if kind is dict:
        return ("d", [(k, canon(x, depth + 1)) for k, x in v.items()])
    if kind in (list, tuple):
        return (kind.__name__, [canon(x, depth + 1) for x in v])
    if isinstance(v, PSLiteral | PSKeyword):
        return (kind.__name__, v.name)
    if isinstance(v, PDFObjRef):
        return ("ref", v.objid)
    if isinstance(v, PDFStream):
        raw = v.rawdata if v.data is None else None
        return ("stream", v.objid, v.genno, raw, canon(v.attrs, depth + 1) if depth < 20 else None)
    if isinstance(v, pdfplumber.page.Page):
        return ("page", kind.__name__, v.page_number, canon(v.bbox), v.is_original)
    return (kind.__name__, re.sub(r"0x[0-9A-Fa-f]+", "@", repr(v)))


def word_kwargs(r: random.Random) -> dict[str, Any]:
    choices = {
        "x_tolerance": lambda: r.choice(FLOATS),
        "y_tolerance": lambda: r.choice(FLOATS),
        "x_tolerance_ratio": lambda: r.choice([None, 0.15, 0.3, 1]),
        "y_tolerance_ratio": lambda: r.choice([None, 0.2]),
        "keep_blank_chars": lambda: r.choice([True, False, 1]),
        "use_text_flow": lambda: r.choice([True, False]),
        "line_dir": lambda: r.choice(DIRS),
        "char_dir": lambda: r.choice(DIRS),
        "line_dir_rotated": lambda: r.choice([None, *DIRS]),
        "char_dir_rotated": lambda: r.choice([None, *DIRS]),
        "vertical_ttb": lambda: r.choice([True, False]),
        "horizontal_ltr": lambda: r.choice([True, False]),
        "extra_attrs": lambda: r.choice(
            [["fontname"], ["size"], ["fontname", "size"], ["size", "fontname"], [], ["mcid"],
             ["non_stroking_color", "size"], ["nope"], ["text"], ["matrix", "ncs"]]
        ),
        "split_at_punctuation": lambda: r.choice([True, False, ".,", "", "-"]),
        "expand_ligatures": lambda: r.choice([True, False]),
    }
    return {k: choices[k]() for k in r.sample(list(choices), r.choice([0, 0, 1, 1, 2, 3]))}


def text_kwargs(r: random.Random) -> dict[str, Any]:
    choices = {
        "layout": lambda: r.choice([True, True, False]),
        "x_density": lambda: r.choice([7.25, 5, 10.5, 0]),
        "y_density": lambda: r.choice([13, 10, 9.5]),
        "x_shift": lambda: r.choice([0, 5, -3.5]),
        "y_shift": lambda: r.choice([0, 20]),
        "layout_width_chars": lambda: r.choice([0, 80, 40]),
        "layout_height_chars": lambda: r.choice([0, 60]),
        "layout_bbox": lambda: r.choice([None, (0, 0, 300, 300), [10.5, 20, 600, 700]]),
        "line_dir_render": lambda: r.choice([None, *DIRS]),
        "char_dir_render": lambda: r.choice([None, *DIRS]),
        "unknown": lambda: 1,
    }
    picked = {k: choices[k]() for k in r.sample(list(choices), r.choice([0, 0, 1, 2, 3]))}
    return {**word_kwargs(r), **picked}


def table_settings(r: random.Random, page: Any) -> dict[str, Any] | None:
    width, height = float(page.width), float(page.height)
    x0, top = float(page.bbox[0]), float(page.bbox[1])
    choices = {
        "vertical_strategy": lambda: r.choice(["lines", "lines_strict", "text", "explicit", "bad"]),
        "horizontal_strategy": lambda: r.choice(["lines", "lines_strict", "text", "explicit"]),
        "explicit_vertical_lines": lambda: [x0 + width * f for f in r.choice([(), (0.1, 0.9), (0.2, 0.5, 0.8)])],
        "explicit_horizontal_lines": lambda: [int(top + height * f) for f in r.choice([(0.1, 0.9), (0.2, 0.5, 0.8)])],
        "snap_tolerance": lambda: r.choice(FLOATS),
        "snap_x_tolerance": lambda: r.choice(FLOATS),
        "join_tolerance": lambda: r.choice(FLOATS),
        "join_y_tolerance": lambda: r.choice(FLOATS),
        "edge_min_length": lambda: r.choice(FLOATS),
        "edge_min_length_prefilter": lambda: r.choice(FLOATS),
        "min_words_vertical": lambda: r.choice([1, 3, 5]),
        "min_words_horizontal": lambda: r.choice([1, 2]),
        "intersection_tolerance": lambda: r.choice(FLOATS),
        "intersection_x_tolerance": lambda: r.choice([-1, *FLOATS]),
        "text_x_tolerance": lambda: r.choice(FLOATS),
        "text_tolerance": lambda: r.choice(FLOATS),
        "text_layout": lambda: True,
        "text_keep_blank_chars": lambda: True,
        "text_use_text_flow": lambda: True,
    }
    if r.random() < 0.3:
        return None
    if r.random() < 0.1:
        rects = page.rects[:3]
        return {"explicit_vertical_lines": rects, "explicit_horizontal_lines": rects}
    return {k: choices[k]() for k in r.sample(list(choices), r.choice([1, 1, 2, 3]))}


def bbox_in(r: random.Random, page: Any) -> tuple[Any, ...]:
    x0, top, x1, bottom = map(float, page.bbox)
    xs = sorted(r.uniform(x0, x1) for _ in range(2))
    ys = sorted(r.uniform(top, bottom) for _ in range(2))
    box = (xs[0], ys[0], xs[1], ys[1])
    if r.random() < 0.3:
        box = tuple(int(v) for v in box)
    if r.random() < 0.05:
        box = (box[2], box[1], box[0], box[3])
    return box


def op_words(r, page, pool):
    kwargs = word_kwargs(r)
    if r.random() < 0.3:
        kwargs["return_chars"] = r.choice([True, True, False])
    words = page.extract_words(**kwargs)
    if kwargs.get("return_chars"):
        at = {id(c): i for i, c in enumerate(page.chars)}
        words = [{**w, "chars": [at.get(id(c)) for c in w["chars"]]} for w in words]
    return words


def op_lines(r, page, pool):
    kwargs = text_kwargs(r) if r.random() < 0.4 else {}
    lines = page.extract_text_lines(
        strip=r.random() < 0.7, return_chars=(chars := r.random() < 0.6), **kwargs
    )
    at = {id(c): i for i, c in enumerate(page.chars)} if chars else {}
    return [{**d, "chars": [at.get(id(c)) for c in d.get("chars", ())]} for d in lines]


def op_search(r, page, pool):
    pattern = r.choice(["the", r"\w+", r"(\d+)\.(\d+)", "a.*e", "(", re.compile("[A-Z]+"), " ", ""])
    found = page.search(
        pattern, regex=r.random() < 0.8, case=r.random() < 0.8, main_group=r.choice([0, 0, 0, 1]),
        return_chars=r.random() < 0.5, return_groups=r.random() < 0.5,
        **(text_kwargs(r) if r.random() < 0.2 else {}),
    )
    return found[:60]


def op_table_text(r, page, pool):
    settings = table_settings(r, page)
    kind = r.choice(["find_tables", "extract_tables", "extract_table", "find_table"])
    result = getattr(page, kind)(settings)
    if kind == "find_tables":
        kwargs = r.choice([{}, {"layout": True}, {"x_tolerance": 1}, text_kwargs(r)])
        return [(t.cells, t.bbox, [x.cells for x in t.rows], t.extract(**kwargs)) for t in result]
    return result.cells if kind == "find_table" and result else result


def op_crop(r, page, pool):
    kind = r.choice(["crop", "crop", "within_bbox", "outside_bbox"])
    kwargs = {"relative": r.random() < 0.2, "strict": r.random() < 0.7}
    pool.append(getattr(page, kind)(bbox_in(r, page), **kwargs))
    return pool[-1]


def op_filter(r, page, pool):
    limit = r.uniform(0, float(page.width))
    pool.append(page.filter(lambda o: o["x0"] < limit))
    return pool[-1]


def op_dedupe(r, page, pool):
    kwargs = r.choice([{}, {}, {"tolerance": 3}, {"tolerance": 0.5, "extra_attrs": ("fontname",)},
                       {"extra_attrs": None}, {"extra_attrs": ("mcid",)}, {"extra_attrs": ("tag", "ncs")}])
    pool.append(page.dedupe_chars(**kwargs))
    return pool[-1]


def op_mutate(r, page, pool):
    kind = r.choice(["text", "drop", "move", "rect", "upright", "add", "edge", "clear"])
    chars = page.chars
    if kind == "rect" and page.rects:
        page.rects[r.randrange(len(page.rects))]["x0"] = r.uniform(0, 300)
    elif kind == "edge" and page.edges:
        page.edges.pop(r.randrange(len(page.edges)))
    elif kind == "clear" and page.lines:
        del page.lines[:]
    elif chars:
        i = r.randrange(len(chars))
        if kind == "text":
            chars[i]["text"] = r.choice(["X", "", "long text", "\ufb01", " ", "\udc80", None])
        elif kind == "drop":
            del chars[i]
        elif kind == "move":
            chars[i][r.choice(["x0", "x1", "top", "bottom", "doctop"])] = r.choice([5, 100.5, True])
        elif kind == "upright":
            chars[i]["upright"] = not chars[i]["upright"]
        elif kind == "add":
            chars.append(dict(chars[i]))
    return kind


def op_textmap(r, page, pool):
    kwargs = r.choice([{}, {}, {"layout": True}, {"use_text_flow": True}])
    tuples = page.get_textmap(**kwargs).tuples
    at = {id(c): i for i, c in enumerate(page.chars)}
    return [(t, at.get(id(c), "gone") if c is not None else None) for t, c in tuples]


def op_objects(r, page, pool):
    objects = page.objects
    assert objects is page.objects and all(objects[k] is page.objects[k] for k in objects)
    return objects


OPS = [
    (6, lambda r, p, pool: p.extract_text(**(text_kwargs(r) if r.random() < 0.7 else {}))),
    (6, op_words),
    (3, op_lines),
    (2, lambda r, p, pool: p.extract_text_simple(**r.choice([{}, {"x_tolerance": 1.5}, {"y_tolerance": 0}, {"bad": 1}]))),
    (3, op_search),
    (5, op_table_text),
    (4, op_crop),
    (1, op_filter),
    (2, op_dedupe),
    (2, op_mutate),
    (2, op_textmap),
    (2, op_objects),
    (1, lambda r, p, pool: p.chars[:50]),
    (1, lambda r, p, pool: [p.rect_edges, p.curve_edges, p.edges][r.randrange(3)]),
    (1, lambda r, p, pool: p.horizontal_edges),
    (1, lambda r, p, pool: p.close()),
    (1, lambda r, p, pool: p.flush_cache(r.choice([None, ["_objects"], ["_edges"], ["_rect_edges"], ["_edges", "_curve_edges"], ["_layout"]]))),
    (1, lambda r, p, pool: p.annots),
    (1, lambda r, p, pool: p.to_dict(r.choice([None, ["char"], ["rect", "line"]]))),
    (1, lambda r, p, pool: (p.width, p.height, p.bbox, p.mediabox, p.cropbox, p.rotation, repr(p))),
    (1, lambda r, p, pool: [repr(o) for o in p.layout][:200]),
    (1, lambda r, p, pool: (p.debug_tablefinder().cells, p.debug_tablefinder().edges)),
]


def run_op(op: Any, seed: int, pool: list[Any], slot: int) -> Any:
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            return canon(op(random.Random(seed), pool[slot], pool))
    except RecursionError:
        return "recursion"
    except Exception as e:
        where = traceback.extract_tb(e.__traceback__)[-1]
        return ("raised", type(e).__name__, re.sub(r"0x[0-9A-Fa-f]+", "@", str(e)), ("at", f"{where.filename}:{where.lineno}"))
