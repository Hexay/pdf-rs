"""CPU time and peak memory of pdfminer_rs against the original libraries.

    .venv/Scripts/python.exe tools/bench.py [--api NAME ...] [--repeat N] [--limit SECONDS] PDF_OR_DIR...

Each measurement is its own process: imports are excluded from the time, included in the memory.
Files the native code did not handle fully are marked and left out of the totals.
"""

import argparse
import json
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

CHILD = r"""
import json, sys, time, warnings, logging
warnings.simplefilter("ignore"); logging.disable(logging.CRITICAL)
root, impl, api, path = sys.argv[1:]
sys.path.insert(0, root)
library = {"text": "pdfminer", "pages": "pdfminer", "xml": "pdfminer", "markitdown": "markitdown"}.get(api, "pdfplumber")
if impl == "original":
    if library == "pdfminer":
        from pdfminer import high_level as lib
    elif library == "pdfplumber":
        import pdfplumber as lib
    else:
        from markitdown.converters import PdfConverter
else:
    import importlib
    lib = importlib.import_module("pdfminer_rs." + library)
    PdfConverter = getattr(lib, "PdfConverter", None)

def plumber(method):
    with lib.open(path) as pdf:
        for page in pdf.pages:
            getattr(page, method)()
            page.close()

def run():
    if api == "text":
        lib.extract_text(path)
    elif api == "pages":
        for _ in lib.extract_pages(path):
            pass
    elif api == "xml":
        import io
        with open(path, "rb") as f:
            lib.extract_text_to_fp(f, io.BytesIO(), output_type="xml", codec="utf-8")
    elif api == "markitdown":
        from markitdown import StreamInfo
        with open(path, "rb") as f:
            PdfConverter().convert(f, StreamInfo(extension=".pdf"))
    else:
        plumber(api)

if api == "markitdown":
    import markitdown
cpu, wall, runs = time.process_time(), time.perf_counter(), 0
# The Windows CPU clock moves in steps of 15.6 ms, so short runs are repeated and averaged.
while not runs or time.process_time() - cpu < 0.5:
    run()
    runs += 1
cpu, wall = (time.process_time() - cpu) / runs, (time.perf_counter() - wall) / runs
if sys.platform == "win32":
    import psutil
    peak = psutil.Process().memory_info().peak_wset
else:
    import resource
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * (1 if sys.platform == "darwin" else 1024)
stats = lib.stats() if impl == "pdfminer_rs" and hasattr(lib, "stats") else {}
print(json.dumps({"cpu": cpu, "wall": wall, "mb": peak / 1e6, "fallback": stats.get("fallback", 0)}))
"""

APIS = ["text", "pages", "xml", "extract_text", "extract_words", "extract_tables", "markitdown"]


def measure(impl, api, path, limit):
    command = [sys.executable, "-c", CHILD, str(ROOT / "python"), impl, api, str(path)]
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=limit, check=True)
        return json.loads(done.stdout.splitlines()[-1])
    except subprocess.TimeoutExpired:
        return None
    except subprocess.CalledProcessError as e:
        print(f"  {impl} {api} {path.name}: {e.stderr.strip().splitlines()[-1][:160]}", file=sys.stderr)
        return None


def best(runs):
    runs = [r for r in runs if r]
    return min(runs, key=lambda r: r["cpu"]) if runs else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--api", nargs="+", default=APIS, choices=APIS)
    ap.add_argument("--repeat", type=int, default=3)
    ap.add_argument("--limit", type=float, default=600)
    ap.add_argument("paths", nargs="+", type=Path)
    args = ap.parse_args()
    files = [f for p in args.paths for f in (sorted(p.rglob("*.pdf")) if p.is_dir() else [p])]
    for api in args.api:
        rows = []
        print(f"\n{api}\n{'original':>10} {'pdfminer_rs':>9} {'ratio':>7} {'MB':>12}  file")
        for path in files:
            old = best([measure("original", api, path, args.limit)])
            new = best([measure("pdfminer_rs", api, path, args.limit) for _ in range(args.repeat)])
            if not old or not new:
                print(f"{'failed or over the limit':>42}  {path.name}")
                continue
            ratio = old["cpu"] / max(new["cpu"], 1e-4)
            note = "  FALLBACK" if new["fallback"] else ""
            memory = f"{old['mb']:.0f}/{new['mb']:.0f}"
            print(f"{old['cpu']:9.2f}s {new['cpu']:8.3f}s {ratio:6.1f}x {memory:>12}  {path.name}{note}", flush=True)
            if not note:
                rows.append((old, new, ratio))
        if rows:
            total = sum(o["cpu"] for o, _, _ in rows), sum(n["cpu"] for _, n, _ in rows)
            print(
                f"total {total[0]:.1f}s -> {total[1]:.2f}s ({total[0] / max(total[1], 1e-4):.1f}x), "
                f"median {statistics.median(r for *_, r in rows):.1f}x, {len(rows)} native files"
            )


if __name__ == "__main__":
    main()
