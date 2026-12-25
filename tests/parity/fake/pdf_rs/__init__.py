"""A stand-in for the port: the original libraries, honest counters and one fault.

PARITY_FAULT chooses the fault. test_harness.py proves that the harness reports each of them.
"""

import math
import os
import sys
import time
import warnings
from typing import Any

FAULT = os.environ.get("PARITY_FAULT", "")


class Counters:
    def __init__(self) -> None:
        self._counts = {"native": 0, "fallback": 0, "native_pages": 0, "fallback_pages": 0}
        self._reasons: dict[str, int] = {}

    def count(self) -> None:
        if FAULT == "silent":
            return
        if FAULT == "fallback":
            self._counts["fallback"] += 1
            self._reasons["fake reason"] = self._reasons.get("fake reason", 0) + 1
        else:
            self._counts["native"] += 1

    def stats(self) -> dict[str, Any]:
        return {**self._counts, "reasons": dict(self._reasons)}


def misbehave() -> None:
    if FAULT == "crash":
        os._exit(77)
    if FAULT == "hang":
        time.sleep(1000)
    if FAULT == "memory":
        hoard = []
        while True:
            hoard.append(bytearray(b"x" * 50_000_000))
            time.sleep(0.05)
    if FAULT == "print":
        print("noise on stdout")
        sys.stdout.flush()
    if FAULT == "warning":
        warnings.warn("something the original does not say", stacklevel=2)
    if FAULT == "exception":
        raise ValueError("not what the original does")


def bend_number(value: Any) -> Any:
    if FAULT == "ulp":
        return math.nextafter(float(value), math.inf)
    if FAULT == "type":
        return int(value) if float(value).is_integer() else value
    return value
