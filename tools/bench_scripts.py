"""Wall time of whole scripts, from launching Python to the result, with either library.

    .venv/Scripts/python.exe tools/bench_scripts.py [--repeat N] [--slow SECONDS] PDF...

The fastest of N runs counts; a script that takes longer than --slow runs only once.
"""

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

TABLES = """
with pdfplumber.open(sys.argv[1]) as pdf:
    for page in pdf.pages:
        page.extract_tables()
        page.close()
"""
SCRIPTS = {
    "pdfminer.six text": (
        "from pdfminer.high_level import extract_text; extract_text(sys.argv[1])",
        "from pdfminer_rs.pdfminer import extract_text; extract_text(sys.argv[1])",
    ),
    "pdfplumber tables": (
        "import pdfplumber" + TABLES,
        "import pdfminer_rs.pdfplumber as pdfplumber" + TABLES,
    ),
    "markitdown": (
        "from markitdown import MarkItDown; MarkItDown().convert(sys.argv[1]).markdown",
        "from pdfminer_rs.markitdown import convert; convert(sys.argv[1])",
    ),
}


def seconds(script, path, repeat, slow):
    env = {**os.environ, "PYTHONPATH": str(ROOT / "python")}
    times = []
    for _ in range(repeat):
        start = time.perf_counter()
        command = [sys.executable, "-c", "import sys; " + script, path]
        subprocess.run(command, env=env, check=True, capture_output=True)
        times.append(time.perf_counter() - start)
        if times[-1] > slow:
            break
    return min(times)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repeat", type=int, default=9)
    ap.add_argument("--slow", type=float, default=3)
    ap.add_argument("pdf", nargs="+")
    args = ap.parse_args()
    print(f"python alone {seconds('pass', '', args.repeat, args.slow):.3f} s")
    for path in args.pdf:
        print(path)
        for name, scripts in SCRIPTS.items():
            old, new = (seconds(s, path, args.repeat, args.slow) for s in scripts)
            print(f"  {name:18} {old:7.3f} s -> {new:6.3f} s  {old / new:5.1f}x", flush=True)


if __name__ == "__main__":
    main()
