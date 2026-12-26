"""pytest plugin: gives the upstream test modules the pdfminer_rs functions and classes.

Loaded with `-p upstream_shim` by upstream_suites.py; it stands in for a conftest because the
upstream checkouts stay untouched. Only the globals of test and tool modules are replaced: pdfminer_rs
itself falls back to the real pdfminer and pdfplumber, which must therefore keep their functions.
"""

import importlib
import json
import os
import sys
from collections.abc import Iterator
from pathlib import Path
from types import ModuleType
from typing import Any

import pdfminer.high_level
import pdfplumber
import pytest

ENABLED = os.environ["PARITY_IMPL"] == "pdfminer_rs"
REPORT = Path(os.environ["PARITY_REPORT"])
MINER = ("extract_text", "extract_pages", "extract_text_to_fp")
PLUMBER = ("open", "PDF")

_outcomes: dict[str, str] = {}


class Overlay(ModuleType):
    """A module with some attributes replaced; everything else is the real module's."""

    def __init__(self, real: ModuleType, replaced: dict[str, Any]) -> None:
        super().__init__(real.__name__, real.__doc__)
        self.__dict__.update(replaced)
        self.__dict__["_real"] = real

    def __getattr__(self, name: str) -> Any:
        return getattr(self.__dict__["_real"], name)


def _replacements() -> dict[int, Any]:
    """id of the original object -> what test modules shall see instead."""
    miner = importlib.import_module("pdfminer_rs.pdfminer")
    plumber = importlib.import_module("pdfminer_rs.pdfplumber")
    functions = {name: getattr(miner, name) for name in MINER}
    classes = {name: getattr(plumber, name) for name in PLUMBER if hasattr(plumber, name)}
    high_level = Overlay(pdfminer.high_level, functions)
    package = {**classes, "pdf": Overlay(pdfplumber.pdf, {k: v for k, v in classes.items()
                                                         if k == "PDF"})}
    found = {id(getattr(pdfminer.high_level, name)): new for name, new in functions.items()}
    found |= {id(getattr(pdfplumber, name)): new for name, new in classes.items() if name != "open"}
    found |= {
        id(pdfminer.high_level): high_level,
        id(pdfminer): Overlay(pdfminer, {"high_level": high_level}),
        id(pdfplumber): Overlay(pdfplumber, package),
    }
    return found


def _modules(items: list[pytest.Item]) -> Iterator[ModuleType]:
    yield from {id(m): m for m in (getattr(i, "module", None) for i in items) if m}.values()
    yield from (m for name, m in list(sys.modules.items()) if name.split(".")[0] == "tools")


def pytest_collection_modifyitems(items: list[pytest.Item]) -> None:
    if not ENABLED:
        return
    replacements = _replacements()
    count = 0
    for module in _modules(items):
        for name, value in list(vars(module).items()):
            if id(value) in replacements:
                setattr(module, name, replacements[id(value)])
                count += 1
    assert count, "nothing to substitute: the shim no longer fits the upstream tests"


def pytest_collectreport(report: pytest.CollectReport) -> None:
    if report.failed:
        _outcomes[report.nodeid] = "collection error"


def pytest_runtest_logreport(report: pytest.TestReport) -> None:
    if report.when == "call" or report.outcome != "passed":
        _outcomes[report.nodeid] = report.outcome


def pytest_sessionfinish() -> None:
    stats = {}
    if ENABLED:
        for name in ("pdfminer_rs.pdfminer", "pdfminer_rs.pdfplumber"):
            stats[name] = sys.modules[name].stats()
    REPORT.write_text(json.dumps({"outcomes": _outcomes, "stats": stats}), encoding="utf-8")
