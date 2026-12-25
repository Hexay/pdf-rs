"""Runs the differential tests in tests/diff against the original libraries, one after another.

    .venv/Scripts/python.exe tools/run_diffs.py [--only NAME ...] [--seed N] [--jobs N] [--logs DIR]

Build first: cargo build --release --workspace --examples
"""

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests/diff"))

from paths import UPSTREAM, example  # noqa: E402


def commands(seed, jobs):
    def exe(name):
        return str(example(name))

    return {
        "fontdata": [exe("fontdata")],
        "parser": [exe("parser"), UPSTREAM, "100000", seed],
        "document": ["--mutated", "3000", "--generated", "4000", "--seed", seed, "--jobs", jobs],
        "cmap": ["--count", "3000", "--seed", seed, "--lexer"],
        "font": ["--seed", seed],
        "interp": ["--random", "20000", "--seed", seed, "--release"],
        "convert": ["--pages", "5", "--workers", jobs],
        "aggregator": [exe("aggregator"), "--random", "20000", "--jobs", jobs],
        "analysis": [exe("analysis"), "random", "--cases", "6000", "--seed", seed, "--jobs", jobs],
        "plumbertext": [exe("plumbertext"), "--random", "100", "--jobs", jobs, "--pdfs", UPSTREAM],
        "table": [exe("table"), "20000", UPSTREAM],
        "filters": ["--seed", seed],
        "pycompat": ["--seed", seed, "--no-corpus"],
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", nargs="+", default=[])
    ap.add_argument("--seed", default="101")
    ap.add_argument("--jobs", default="4")
    ap.add_argument("--logs", type=Path, default=ROOT / "target/diff-logs")
    args = ap.parse_args()
    args.logs.mkdir(parents=True, exist_ok=True)
    failed = []
    for name, extra in commands(args.seed, args.jobs).items():
        script = ROOT / f"tests/diff/{name}.py"
        if (args.only and name not in args.only) or not script.exists():
            continue
        log = args.logs / f"{name}.log"
        start = time.monotonic()
        env = {**os.environ, "WORKERS": args.jobs}
        with log.open("w", encoding="utf-8") as out:
            command = [sys.executable, script, *extra]
            code = subprocess.run(command, stdout=out, stderr=out, check=False, env=env).returncode
        print(f"{name}: exit {code} in {time.monotonic() - start:.0f} s", flush=True)
        for line in log.read_text(encoding="utf-8", errors="replace").splitlines()[-6:]:
            print("   ", line[:220], flush=True)
        if code:
            failed.append(name)
    print("FAILED: " + ", ".join(failed) if failed else "all passed")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
