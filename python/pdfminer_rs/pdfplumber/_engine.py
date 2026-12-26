"""Counters, the native-or-original switch, and the objects of one page parse."""

from collections.abc import Callable
from typing import Any

from pdfminer_rs import _native
from pdfminer_rs.pdfminer._stats import Stats

STATS = Stats()

# What a native attempt may raise when it meets input only the original handles. Anything else,
# such as PdfminerException, is what the original itself raises here.
DECLINES = (
    _native.NativeUnsupported,
    TypeError,
    ValueError,
    LookupError,
    AttributeError,
    ArithmeticError,
)

# extra_attrs the engine knows without building char dicts.
NATIVE_ATTRS = frozenset(["fontname", "size"])


def either(native: Callable[..., Any], original: Callable[..., Any], kwargs: dict[str, Any]) -> Any:
    """`native(**kwargs)`, or `original(**kwargs)` when the engine declines or when someone has
    replaced pdfplumber's own method."""
    try:
        if not original.__module__.startswith(("pdfplumber.", "pdfminer_rs.")):
            raise _native.NativeUnsupported("patched method")
        result = native(**kwargs)
    except DECLINES as e:
        STATS.decline(reason(e))
        STATS.add(fallback=1)
    else:
        STATS.add(native=1)
        return result
    return original(**kwargs)


def reason(e: BaseException) -> str:
    return str(e) if isinstance(e, _native.NativeUnsupported) else f"{type(e).__name__}: {e}"


class Source:
    """What one parse of a page (or of a page derived from it) produced.

    `native` never changes. The dicts are made on demand, once. A caller can change them, so as
    soon as they exist, text must be computed from them: `clean` is then False.
    """

    def __init__(
        self,
        native: _native.ObjectSet,
        context: tuple[Any, int, Any],
        owner: "Source | None" = None,
        shared: "Source | None" = None,
    ) -> None:
        self.native = native
        # Arguments of `ObjectSet.build`: document, page number, unicode normalisation.
        self.context = context
        # None instead of self: a cycle would keep a closed page's objects until the next full
        # garbage collection.
        self._owner = owner
        # `dedupe_chars` hands on the parent's own lists, except for chars.
        self.shared = shared
        self._lists: dict[str, list[dict[str, Any]]] | None = None
        self._dicts: dict[str, tuple[dict[str, Any], ...]] = {}
        self._chars: list[dict[str, Any]] = []

    @property
    def owner(self) -> "Source":
        """The source whose dicts this one shares; crops copy dicts, so they own theirs."""
        return self._owner or self

    @property
    def clean(self) -> bool:
        return self.owner._lists is None

    def fresh(self) -> dict[str, list[dict[str, Any]]]:
        """New, unshared dicts with the values as parsed."""
        return self.native.build(*self.context)

    def objects(self) -> dict[str, list[dict[str, Any]]]:
        """The dict for `page.objects`; its lists and their dicts are the same every time."""
        if self._lists is None:
            if self.owner is self:
                lists = self.fresh()
                self._dicts = {kind: tuple(objs) for kind, objs in lists.items()}
            else:
                self.owner.objects()
                lists = self.native.select(self.owner._dicts)
            if self.shared is not None:
                for kind, objs in self.shared.objects().items():
                    if kind != "char":
                        lists[kind] = objs
            # A copy: the list in `lists` is the caller's to change.
            self._chars = list(lists.get("char", ()))
            self._lists = lists
        return dict(self._lists)

    def char_dicts(self) -> list[dict[str, Any]]:
        """Index for index the chars of `native`."""
        self.objects()
        return self._chars
