"""Run an implementation over the corpus and compare it with the oracle cache.

Usage: python -P run.py [--impl pdfminer_rs|original] [--file TEXT ...] [--api PREFIX ...]
                        [--failed] [--sample N] [--jobs N] [--verbose]
Exit status 1 when anything mismatches. See docs/PARITY.md.
"""

import argparse
import json
import sys
import threading
import time
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))

import compare  # noqa: E402
from apis import GROUPS, LAYOUT_GROUPS  # noqa: E402
from impls import NAMES  # noqa: E402
from pool import Worker, run_parallel  # noqa: E402
from store import Store, default_corpus, variant_result  # noqa: E402

PACKAGE = Path(__file__).resolve().parents[2] / "python"


class Results:
    """What all threads found, and the summary."""

    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.counts: dict[str, Counter[str]] = defaultdict(Counter)
        self.reasons: dict[str, set[str]] = defaultdict(set)
        self.reason_counts: Counter[str] = Counter()
        self.mismatches: dict[str, list[dict[str, str]]] = defaultdict(list)
        self.failed: set[tuple[str, str]] = set()
        self.files = 0

    def add(self, path: str, group: str, verdict: compare.Verdict) -> None:
        with self.lock:
            self.counts[verdict.section][verdict.verdict] += 1
            for reason, count in verdict.reasons.items():
                self.reasons[reason].add(path)
                self.reason_counts[reason] += count
            if verdict.verdict == compare.MISMATCH:
                self.failed.add((path, group))

    def explain(self, label: str, example: dict[str, str]) -> None:
        with self.lock:
            self.mismatches[label].append(example)

    def report(self, examples: int, verbose: bool) -> None:
        total: Counter[str] = Counter()
        width = max([len(s) for s in self.counts] + [10])
        lines = []
        for section, counts in self.counts.items():
            total.update(counts)
            quiet = set(counts) <= {compare.NATIVE, compare.UNCOUNTED, compare.NO_ORACLE}
            if verbose or not quiet:
                lines.append(self._row(section, counts, width))
        header = " ".join(f"{v:>10}" for v in compare.VERDICTS)
        print(f"{self.files} files\n{'':{width}} {header}")
        print("\n".join([*lines, self._row("all", total, width)]))
        if self.reason_counts:
            print("\nfallback reasons (files, times)")
            for reason, files in sorted(self.reasons.items(), key=lambda r: -len(r[1]))[:25]:
                print(f"  {len(files):5} {self.reason_counts[reason]:7} {reason[:140]}")
        if self.mismatches:
            print("\nmismatches by first difference")
        for label, found in sorted(self.mismatches.items(), key=lambda m: -len(m[1])):
            print(f"  {len(found):5} {label}")
            for example in found[: 20 if verbose else examples]:
                print(f"        {example['file']} {example['unit']} {example['where']}")
                if example["expected"] or example["got"]:
                    print(f"          expected {example['expected']!r}")
                    print(f"          got      {example['got']!r}")

    @staticmethod
    def _row(name: str, counts: "Counter[str]", width: int) -> str:
        return f"{name:{width}} " + " ".join(f"{counts[v] or '-':>10}" for v in compare.VERDICTS)


class Originals:
    """The original's workers for showing differences, shared because most runs need few."""

    def __init__(self, args: argparse.Namespace) -> None:
        memory = args.memory * 1024 * 1024
        self._workers = {v: Worker(v, [], memory) for v in ("original", "creation")}
        self._locks = {v: threading.Lock() for v in self._workers}
        self.left = args.explain

    def ask(self, variant: str, seconds: float, **request: Any) -> dict[str, Any]:
        with self._locks[variant]:
            self.left -= 1
            return self._workers[variant].ask(seconds, **request)

    def close(self) -> None:
        for worker in self._workers.values():
            worker.stop()


class Checker:
    """One thread's worker and the per-file job."""

    def __init__(
        self, store: Store, args: argparse.Namespace, results: Results, originals: Originals
    ) -> None:
        self._store = store
        self._results = results
        self._timeout = args.timeout
        memory = args.memory * 1024 * 1024
        extra = [str(p) for p in args.python_path] if args.impl == "pdfminer_rs" else []
        self._tested = Worker(args.impl, extra, memory)
        self._originals = originals

    def __call__(self, job: tuple[dict[str, Any], list[str]]) -> None:
        entry, groups = job
        oracle = self._store.load_oracle(entry)
        for group in groups:
            if group not in oracle:
                self._results.add(entry["path"], group, compare.Verdict(group, compare.NO_ORACLE))
                continue
            if oracle[group]["original"].get("failure") in ("timeout", "memory"):
                answer: dict[str, Any] = {}
            else:
                answer = self._tested.ask(self._timeout, group=group, path=self._path(entry))
            wrong = []
            for verdict in compare.judge(group, answer, oracle[group]):
                if self._is_chance(entry, group, verdict, oracle[group]):
                    verdict.verdict = compare.EXPLAINED
                self._results.add(entry["path"], group, verdict)
                if verdict.verdict == compare.MISMATCH:
                    wrong.append(verdict)
            if wrong:
                self._explain(entry, group, wrong, oracle[group])
        with self._results.lock:
            self._results.files += 1

    def _is_chance(
        self, entry: dict[str, Any], group: str, verdict: compare.Verdict, oracle: dict[str, Any]
    ) -> bool:
        """Whether the original, rerun as a fallback, broke ties in a way the oracle never saw:
        then it does not do so every time. Native code has no such excuse."""
        if verdict.verdict != compare.MISMATCH or verdict.producer == compare.NATIVE:
            return False
        if not verdict.units or group not in LAYOUT_GROUPS:
            return False
        for _ in range(3):
            answer = self._tested.ask(self._timeout, group=group, path=self._path(entry))
            if all(
                v.verdict != compare.MISMATCH
                for v in compare.judge(group, answer, oracle)
                if v.section == verdict.section
            ):
                return True
        return False

    def _path(self, entry: dict[str, Any]) -> str:
        return str(self._store.path(entry))

    def _explain(
        self,
        entry: dict[str, Any],
        group: str,
        wrong: list[compare.Verdict],
        oracle: dict[str, Any],
    ) -> None:
        def note(section: str, unit: str, found: tuple[str, str, str, str]) -> None:
            label, where, expected, got = found
            example = {"file": entry["path"], "unit": unit, "where": where}
            self._results.explain(f"{section}: {label}", {**example, "expected": expected, "got": got})

        wanted = [[v.section, v.units[0]] for v in wrong if v.units]
        for verdict in wrong:
            if verdict.note:
                first, _, rest = verdict.note.partition("\n")
                note(verdict.section, "-", (first, rest[-600:], "", ""))
        if not wanted:
            return
        if self._originals.left <= 0:
            for section, unit in wanted:
                note(section, unit, ("not examined, see --explain", "", "", ""))
            return
        variant = "creation" if group in LAYOUT_GROUPS else "original"
        request = {"group": group, "path": self._path(entry), "wanted": wanted}
        answers = [
            self._originals.ask(variant, self._timeout, **request),
            self._tested.ask(self._timeout, **request),
        ]
        details = [
            {(s, u): items for s, u, items in answer.get("details", [])} for answer in answers
        ]
        cached = variant_result(oracle, variant).get("sections", {})
        for section, unit in wanted:
            expected, got = (d.get((section, unit), ["no such unit"]) for d in details)
            found = compare.first_difference(expected, got)
            fresh = answers[0].get("sections", {}).get(section, {}).get(unit)
            if fresh != cached.get(section, {}).get(unit):
                found = ("the original here differs from the cached oracle", *found[1:])
            elif expected == got:
                found = ("gone when run again", *found[1:])
            note(section, unit, found)

    def close(self) -> None:
        self._tested.stop()


def newest_change(paths: list[Path]) -> float:
    files = (f for p in paths for f in p.rglob("*") if f.suffix in (".py", ".pyd", ".so"))
    return max((f.stat().st_mtime for f in files), default=0)


def choose(store: Store, args: argparse.Namespace, last: Path) -> list[Any]:
    groups = [g for g in GROUPS if not args.api or any(g.startswith(a) for a in args.api)]
    if not groups:
        raise SystemExit(f"--api takes prefixes of {', '.join(GROUPS)}")
    jobs = [(entry, groups) for entry in store.select(args.file, args.sample)]
    if args.failed:
        failed = {tuple(x) for x in json.loads(last.read_text(encoding="utf-8"))}
        jobs = [(e, [g for g in gs if (e["path"], g) in failed]) for e, gs in jobs]
    return sorted((j for j in jobs if j[1]), key=lambda j: -j[0]["size"])


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--impl", choices=NAMES, default="pdfminer_rs")
    parser.add_argument("--corpus", type=Path, default=None)
    parser.add_argument("--python-path", type=Path, nargs="+", default=[PACKAGE])
    parser.add_argument("--file", nargs="+", default=[], help="path, hash or origin substrings")
    parser.add_argument("--api", nargs="+", default=[], help="group name prefixes")
    parser.add_argument("--failed", action="store_true", help="only what mismatched last time")
    parser.add_argument("--sample", type=int, default=1, help="every Nth file")
    parser.add_argument("--jobs", type=int, default=6, help="processes, plus up to two")
    parser.add_argument("--explain", type=int, default=300, help="most differences to look up")
    parser.add_argument("--timeout", type=float, default=300)
    parser.add_argument("--memory", type=int, default=2500, help="MB per worker")
    parser.add_argument("--examples", type=int, default=2, help="per mismatch group")
    parser.add_argument("--verbose", action="store_true", help="every section, more examples")
    args = parser.parse_args()

    sys.stdout.reconfigure(errors="backslashreplace")  # type: ignore[union-attr]
    store = Store((args.corpus or default_corpus()).resolve())
    last = store.corpus / f"last-failures-{args.impl}.json"
    jobs = choose(store, args, last)
    results = Results()
    start = time.monotonic()
    tested_state = newest_change(args.python_path)
    originals = Originals(args)
    try:
        run_parallel(
            min(args.jobs, len(jobs)), jobs, lambda: Checker(store, args, results, originals)
        )
    finally:
        originals.close()
    results.report(args.examples, args.verbose)
    if args.impl == "pdfminer_rs" and newest_change(args.python_path) != tested_state:
        print("\nWARNING: pdfminer_rs changed during the run, the results mix two versions")
    last.write_text(json.dumps(sorted(results.failed)), encoding="utf-8")
    print(f"\n{time.monotonic() - start:.0f}s, {len(results.failed)} (file, group) pairs mismatch")
    sys.exit(bool(results.failed))


if __name__ == "__main__":
    main()
