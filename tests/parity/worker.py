"""Child process: runs one group on one file per request and answers with digests.

Usage: python worker.py IMPLEMENTATION [extra sys.path entry ...]. JSON lines on stdin/stdout.
"""

import faulthandler
import gc
import json
import logging
import os
import sys
import time
import warnings
from pathlib import Path
from typing import Any

sys.path[:0] = [*sys.argv[2:], str(Path(__file__).resolve().parent)]

import apis  # noqa: E402
import impls  # noqa: E402
from canon import digest, scrub  # noqa: E402


def _warned(caught: list[warnings.WarningMessage]) -> list[str]:
    """Deprecations raised inside dependencies are not part of the libraries' behaviour."""
    hidden = (DeprecationWarning, PendingDeprecationWarning, ResourceWarning)
    return [
        f"{w.category.__name__}: {scrub(str(w.message))}"
        for w in caught
        if not issubclass(w.category, hidden)
    ]


def _merge(total: dict[str, Any], delta: dict[str, Any]) -> None:
    for key, value in delta.items():
        if isinstance(value, dict):
            _merge(total.setdefault(key, {}), value)
        else:
            total[key] = total.get(key, 0) + value


def run(impl: impls.Implementation, group: str, path: Path, wanted: list[list[str]] | None) -> Any:
    sections: dict[str, dict[str, str]] = {}
    stats: dict[str, dict[str, Any]] = {}
    details: list[tuple[str, str, list[str]]] = []
    before = impl.stats()
    section = group

    def account() -> None:
        nonlocal before
        if before is not None:
            after = impl.stats()
            _merge(stats.setdefault(section, {}), impls.stats_delta(before, after))
            before = after

    def record(section: str, unit: str, items: list[str]) -> None:
        sections.setdefault(section, {})[unit] = digest(items)
        if wanted is not None and [section, unit] in wanted:
            details.append((section, unit, items))

    impl.before_group()
    start = time.perf_counter()
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        for section, unit, items in apis.GROUPS[group](impl, path):
            account()
            record(section, unit, items)
        account()  # what the implementation counts only when the call ends
    record(f"{group}.warnings", "all", _warned(caught))
    seconds = round(time.perf_counter() - start, 3)
    answer = {"sections": sections, "seconds": seconds}
    if before is not None:
        answer["stats"] = stats
    if wanted is not None:
        answer["details"] = details
    return answer


def main() -> None:
    # Whatever the libraries print must not reach the protocol stream.
    answers = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    faulthandler.enable()
    logging.disable(logging.CRITICAL)
    impl = impls.load(sys.argv[1])

    def reply(value: Any) -> None:
        answers.write(json.dumps(value) + "\n")
        answers.flush()

    reply({"pid": os.getpid()})
    for line in sys.stdin:
        request = json.loads(line)
        try:
            answer = run(impl, request["group"], Path(request["path"]), request.get("wanted"))
        except MemoryError:
            answer = {"failure": "memory"}
        except Exception as e:  # noqa: BLE001
            answer = {"failure": f"harness: {type(e).__name__}: {e}"}
        gc.collect()
        reply(answer)


if __name__ == "__main__":
    main()
