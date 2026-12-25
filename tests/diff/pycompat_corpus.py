"""Real inputs for pycompat.py: numbers, strings and geometry from the upstream PDFs."""

import logging
import re
import time
import warnings
from itertools import islice

from paths import UPSTREAM

NUMBER = re.compile(rb"[-+]?[0-9]*\.?[0-9]+(?:\.[0-9]*)?|[-+.0-9]+")
SECONDS_PER_FILE = 4


def walk(item):
    yield item
    if hasattr(item, "__iter__"):
        for child in item:
            yield from walk(child)


def add_page(cases, page, seen):
    from pdfminer.layout import LTChar, LTComponent, LTTextContainer

    columns = {"x0": [], "y1": [], "width": []}
    for item in walk(page):
        if isinstance(item, LTChar):
            if (item.matrix, item.bbox) not in seen:
                seen.add((item.matrix, item.bbox))
                cases.matrix([*item.matrix, *item.bbox, item.size, item.adv])
        if isinstance(item, LTTextContainer) and item.get_text() not in seen:
            seen.add(item.get_text())
            cases.text(item.get_text())
        if isinstance(item, LTComponent):
            for name, column in columns.items():
                value = getattr(item, name)
                column.append(value)
                if value not in seen:
                    seen.add(value)
                    cases.number(value)
    for column in columns.values():
        cases.sum(column)
        cases.sum([round(v) if i % 5 == 0 else v for i, v in enumerate(column)])
        for i in range(0, len(column), 7):
            cases.sum(column[i : i + 7])


def add_streams(cases, path, seen):
    from pdfminer.pdfpage import PDFPage

    with open(path, "rb") as f:
        for page in islice(PDFPage.get_pages(f), 3):
            for stream in page.contents:
                data = stream.resolve().get_data() if hasattr(stream, "resolve") else stream.get_data()
                for token in set(NUMBER.findall(data[:2_000_000])) - seen:
                    seen.add(token)
                    cases.data(token)
                for token in set(re.findall(rb"\([^()]{0,60}\)", data[:2_000_000])) - seen:
                    seen.add(token)
                    cases.data(token)


def add_corpus(cases):
    from pdfminer.high_level import extract_pages

    logging.disable(logging.CRITICAL)
    warnings.simplefilter("ignore")
    before, seen, unreadable, pages = len(cases.requests), set(), 0, 0
    paths = sorted(UPSTREAM.rglob("*.pdf"))
    for path in paths:
        start = time.monotonic()
        try:
            add_streams(cases, path, seen)
            for page in islice(extract_pages(path), 3):
                pages += 1
                add_page(cases, page, seen)
                if time.monotonic() - start > SECONDS_PER_FILE:
                    break
        except Exception:  # encrypted or deliberately broken samples
            unreadable += 1
    added = len(cases.requests) - before
    print(f"corpus: {len(paths)} files ({unreadable} raised), {pages} pages, {added} cases")
