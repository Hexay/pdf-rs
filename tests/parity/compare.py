"""Verdicts: a result against the oracle, unit by unit, and the first difference in words."""

import re
from dataclasses import dataclass, field
from typing import Any

from store import variant_result

NATIVE = "native"  # equal, and the counters prove that native code produced it
FALLBACK = "fallback"  # equal, but the original library produced at least part of it
UNCOUNTED = "uncounted"  # equal, but no counter moved: proves nothing about native code
EXPLAINED = "explained"  # equal only to a run in which the original disagrees with itself
MISMATCH = "mismatch"
NO_ORACLE = "no oracle"  # the original ran into the time or memory limit
VERDICTS = (NATIVE, FALLBACK, UNCOUNTED, EXPLAINED, MISMATCH, NO_ORACLE)


@dataclass
class Verdict:
    section: str
    verdict: str
    units: list[str] = field(default_factory=list)  # the mismatching ones
    reasons: dict[str, int] = field(default_factory=dict)
    note: str = ""
    producer: str = UNCOUNTED


def _producer(stats: dict[str, Any] | None) -> str:
    if stats is None:
        return UNCOUNTED
    if stats.get("fallback") or stats.get("fallback_pages") or stats.get("reasons"):
        return FALLBACK
    return NATIVE if stats.get("native") or stats.get("native_pages") else UNCOUNTED


def _section(name: str, got: dict[str, str], runs: list[dict[str, str]], producer: str) -> Verdict:
    original = runs[0]
    explained, wrong = False, []
    for unit in dict.fromkeys([*original, *got]):
        value = got.get(unit)
        if value == original.get(unit):
            continue
        others = [run.get(unit) for run in runs[1:]]
        unstable = any(other != original.get(unit) for other in others)
        # The original's own addresses decide a rerun, so any order of ties is right there.
        if value in others or (unstable and producer != NATIVE):
            explained = True
        else:
            wrong.append(unit)
    if wrong:
        return Verdict(name, MISMATCH, wrong, producer=producer)
    return Verdict(name, EXPLAINED if explained else producer)


def judge(group: str, answer: dict[str, Any], oracle: dict[str, Any]) -> list[Verdict]:
    """One verdict per section of the group."""
    original = oracle["original"]
    if original.get("failure") in ("timeout", "memory"):
        return [Verdict(group, NO_ORACLE)]
    if "failure" in answer or "failure" in original:
        got, expected = answer.get("failure", "a result"), original.get("failure", "a result")
        if got == expected:
            return [Verdict(group, UNCOUNTED)]
        note = f"{got} instead of {expected}"
        return [Verdict(group, MISMATCH, note=f"{note}\n{answer.get('stderr', '')}".strip())]

    runs = [variant_result(oracle, v) for v in ("original", "creation", "shuffled")]
    tables = [run.get("sections", {}) for run in runs]
    stats = answer.get("stats")
    verdicts = []
    for name in dict.fromkeys([*tables[0], *answer["sections"]]):
        counted = None if stats is None else stats.get(name, {})
        got = answer["sections"].get(name, {})
        verdict = _section(name, got, [t.get(name, {}) for t in tables], _producer(counted))
        verdict.reasons = (counted or {}).get("reasons", {})
        verdicts.append(verdict)
    if any(v.section.endswith(".open") and v.verdict == FALLBACK for v in verdicts):
        # The original's document object: nothing done with it is counted any more.
        for verdict in verdicts:
            if verdict.verdict == UNCOUNTED:
                verdict.verdict = FALLBACK
    # Nobody counts warnings, so an equal set of them is not worth a row.
    return [v for v in verdicts if v.verdict == MISMATCH or not v.section.endswith(".warnings")]


_KEY = re.compile(r"'(\w+)': |(?<![\w'])(\w+)=")
_TOKEN = re.compile(r"[-+.\w]+")


def _number(text: str) -> int | float | None:
    for kind in (int, float):
        try:
            return kind(text)
        except ValueError:
            pass
    return None


def _token_at(text: str, position: int) -> str:
    for match in _TOKEN.finditer(text):
        if match.start() <= position <= match.end():
            return match.group()
    return ""


def _nature(expected: str, got: str) -> str:
    a, b = _number(expected), _number(got)
    if a is None or b is None:
        return ""
    if type(a) is not type(b):
        return "int against float"
    if a != b and abs(a - b) <= 1e-9 * max(abs(a), abs(b)):
        return "last digits"
    return "other number"


def _field(item: str, position: int) -> str:
    """Node type and key in front of the difference."""
    head = item[:position]
    keys = [m.group(1) or m.group(2) for m in _KEY.finditer(head)]
    node = re.match(r"\d+ (LT\w+)", item)
    return " ".join(x for x in (node and node.group(1), keys[-1] if keys else None) if x)


def _snippet(item: str, position: int) -> str:
    start = max(0, position - 40)
    return ("..." if start else "") + item[start : position + 80]


def first_difference(expected: list[str], got: list[str]) -> tuple[str, str, str, str]:
    """(label for grouping, where, expected snippet, actual snippet)."""
    if expected[:1] == ["exception"] or got[:1] == ["exception"]:
        kinds = [
            x[1].split(":")[0] if x[:1] == ["exception"] else "a result" for x in (expected, got)
        ]
        texts = [x[1] if x[:1] == ["exception"] else f"{len(x)} items" for x in (expected, got)]
        label = f"{kinds[1]} instead of {kinds[0]}" if kinds[0] != kinds[1] else "message"
        return label, "exception", texts[0], texts[1]
    for index, (a, b) in enumerate(zip(expected, got, strict=False)):
        if a == b:
            continue
        length = min(len(a), len(b))
        position = next((i for i in range(length) if a[i] != b[i]), length)
        nature = _nature(_token_at(a, position), _token_at(b, position))
        label = " / ".join(x for x in (_field(a, position), nature) if x) or "content"
        return label, f"item {index}", _snippet(a, position), _snippet(b, position)
    extra = (expected if len(expected) > len(got) else got)[min(len(expected), len(got)) :]
    side = "missing items" if len(expected) > len(got) else "additional items"
    return side, f"{len(expected)} items against {len(got)}", "", (extra or [""])[0][:120]
