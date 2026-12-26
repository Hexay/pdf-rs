"""How the original is run for the oracle; see NAMES. Part of the oracle version.

original   as installed
shuffled   on a heap whose free slots are in random order, and with `id()` in pdfminer.layout
           replaced by reverse creation order: a possible outcome of the original in which every
           dependence on addresses should show
creation   with that `id()` replaced by creation order: the tie-break that docs/CONTRACT.md rule 7
           prescribes, and hence the exact expectation for pdfminer_rs
"""

import builtins
import itertools
import random
from typing import Any

from canon import SERIAL

NAMES = ("original", "shuffled", "creation")


def order_ids(step: int) -> None:
    """Make `id()` in pdfminer.layout count up or down in the order of creation."""
    import pdfminer.layout as layout

    counter = itertools.count(step, step)

    def number(cls: type) -> None:
        original = cls.__init__

        def init(self: Any, *args: Any, **kwargs: Any) -> None:
            setattr(self, SERIAL, next(counter))
            original(self, *args, **kwargs)

        cls.__init__ = init  # type: ignore[misc]

    number(layout.LTTextBox)
    number(layout.LTTextGroup)
    layout.id = lambda x: getattr(x, SERIAL, None) or builtins.id(x)  # type: ignore[attr-defined]


def prepare(name: str) -> None:
    if name == "shuffled":
        order_ids(-1)
    elif name == "creation":
        order_ids(1)


def shuffled_heap() -> list[Any]:
    """Leave the small-object free lists in random order for everything allocated next, as long
    as the caller keeps the result."""
    blocks: list[Any] = [bytearray(random.randrange(1, 480)) for _ in range(60_000)]
    blocks += [{i: None} for i in range(20_000)]
    random.shuffle(blocks)
    return blocks[::3]
