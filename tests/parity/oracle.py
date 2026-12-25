"""Run the original libraries over the corpus once and cache what they return.

Usage: python -P oracle.py [--jobs N] [--file TEXT ...] [--sample N] [--status]
Every group runs in three variants (see variants.py). Finished files are skipped, so the build can
be interrupted and resumed. See docs/PARITY.md.
"""

import argparse
import sys
import threading
import time
from collections import Counter
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

from apis import GROUPS, LAYOUT_GROUPS  # noqa: E402
from pool import Worker, run_parallel  # noqa: E402
from store import SAME, Store, default_corpus, variant_result  # noqa: E402
from variants import NAMES as VARIANTS  # noqa: E402


def same_result(a: dict[str, Any], b: dict[str, Any]) -> bool:
    return a.get("sections") == b.get("sections") and a.get("failure") == b.get("failure")


def usable(groups: dict[str, Any], retry: bool) -> dict[str, Any]:
    """The cached groups to keep; with retry, not the ones where any variant has no result."""
    if not retry:
        return groups
    return {
        name: results
        for name, results in groups.items()
        if not any("failure" in r for r in results.values() if r != SAME)
    }


class Builder:
    """One thread's workers and the per-file job."""

    def __init__(self, store: Store, args: argparse.Namespace, progress: "Progress") -> None:
        self._store = store
        self._progress = progress
        self._timeout = args.timeout
        self._retry = args.retry
        memory = args.memory * 1024 * 1024
        self._workers = {name: Worker(name, [], memory) for name in VARIANTS}

    def _group(self, path: str, group: str) -> dict[str, Any]:
        results: dict[str, Any] = {}
        for variant in VARIANTS:
            if variant == "creation" and group not in LAYOUT_GROUPS:
                continue
            answer = self._workers[variant].ask(self._timeout, group=group, path=path)
            answer.pop("stderr", None)
            if variant != "original" and same_result(answer, results["original"]):
                results[variant] = SAME
            else:
                results[variant] = answer
            if variant == "original" and answer.get("failure") in ("timeout", "memory"):
                break  # nothing to compare with, and the other variants cost as much again
        return results

    def __call__(self, entry: dict[str, Any]) -> None:
        path = str(self._store.path(entry))
        groups = usable(self._store.load_oracle(entry), self._retry)
        for group in GROUPS:
            if group not in groups:
                groups[group] = self._group(path, group)
        self._store.save_oracle(entry, groups, sys.platform)
        self._progress.done(entry, groups)

    def close(self) -> None:
        for worker in self._workers.values():
            worker.stop()


class Progress:
    def __init__(self, total: int) -> None:
        self._total = total
        self._count = 0
        self._start = time.monotonic()
        self._lock = threading.Lock()

    def done(self, entry: dict[str, Any], groups: dict[str, Any]) -> None:
        failures = [f"{g}:{r['original']['failure']}" for g, r in groups.items()
                    if "failure" in r["original"]]
        with self._lock:
            self._count += 1
            if failures or self._count % 50 == 0 or self._count == self._total:
                elapsed = time.monotonic() - self._start
                print(f"{self._count}/{self._total} {elapsed:.0f}s {entry['path']} "
                      f"{' '.join(failures)}", flush=True)


def status(store: Store, entries: list[dict[str, Any]]) -> None:
    complete = 0
    failures: Counter[str] = Counter()
    unstable: Counter[str] = Counter()
    seconds: Counter[str] = Counter()
    for entry in entries:
        groups = store.load_oracle(entry)
        complete += len(groups) == len(GROUPS)
        for group, results in groups.items():
            original = results["original"]
            seconds[group] += original.get("seconds", 0)
            if "failure" in original:
                failures[f"{group}: {original['failure'].split(':')[0]}"] += 1
                continue
            for variant in VARIANTS[1:]:
                if not same_result(original, variant_result(results, variant)):
                    unstable[f"{group}: {variant}"] += 1
    print(f"oracle {store.version}: {complete} of {len(entries)} files complete")
    for title, counts in (("no result", failures), ("differs from the first run", unstable)):
        for name, count in sorted(counts.items()):
            print(f"  {title:28} {count:5} {name}")
    print("  original's seconds:", {k: round(v) for k, v in seconds.items()})


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, default=None)
    parser.add_argument("--jobs", type=int, default=4, help="three processes each, one busy")
    parser.add_argument("--timeout", type=float, default=300, help="seconds per group and variant")
    parser.add_argument("--memory", type=int, default=2500, help="MB per worker")
    parser.add_argument("--file", nargs="+", default=[], help="path, hash or origin substrings")
    parser.add_argument("--sample", type=int, default=1, help="every Nth file")
    parser.add_argument("--retry", action="store_true", help="redo timeouts and other failures")
    parser.add_argument("--status",action="store_true", help="only describe the cache")
    args = parser.parse_args()

    store = Store((args.corpus or default_corpus()).resolve())
    entries = store.select(args.file, args.sample)
    if not args.status:
        missing = [
            e for e in entries if len(usable(store.load_oracle(e), args.retry)) < len(GROUPS)
        ]
        missing.sort(key=lambda e: -e["size"])  # big files first, so none is left for the end
        print(f"{len(missing)} of {len(entries)} files to do", flush=True)
        progress = Progress(len(missing))
        run_parallel(args.jobs, missing, lambda: Builder(store, args, progress))
    status(store, entries)


if __name__ == "__main__":
    main()
