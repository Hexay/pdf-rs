"""Run the test suites of pdfminer.six and pdfplumber on pdfminer_rs, next to a run on the original.

Usage: python -P upstream_suites.py [--impl pdfminer_rs|original] [--suite NAME ...]
                                    [--upstream DIR] [--python-path DIR] [-- pytest arguments]
A test counts against pdfminer_rs only if it passes on the original. Exit status 1 if there is one.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
sys.path.append(str(HERE.parent / "diff"))

from paths import UPSTREAM  # noqa: E402

PACKAGE = HERE.parents[1] / "python"
SUITES = ("pdfminer.six", "pdfplumber")


def run_suite(root: Path, impl: str, package: Path, extra: list[str]) -> dict[str, Any]:
    with tempfile.TemporaryDirectory() as scratch:
        config = Path(scratch) / "pytest.ini"
        config.write_text("[pytest]\n", encoding="utf-8")
        report = Path(scratch) / "report.json"
        environment = {
            **os.environ,
            "PARITY_IMPL": impl,
            "PARITY_REPORT": str(report),
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONPATH": os.pathsep.join([str(HERE), str(package)]),
        }
        # -P: the checkout holds a pdfminer without the compiled CMaps next to its tests.
        command = [sys.executable, "-P", "-m", "pytest", "-q", "--tb=short", "-c", str(config)]
        command += ["--rootdir", str(root), "-p", "no:cacheprovider", "-p", "upstream_shim"]
        done = subprocess.run(
            [*command, str(root / "tests"), *extra],
            cwd=root,
            env=environment,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if not report.exists():
            raise SystemExit(f"pytest did not finish\n{done.stdout[-3000:]}{done.stderr[-3000:]}")
        return {**json.loads(report.read_text(encoding="utf-8")), "output": done.stdout}


def describe(outcomes: dict[str, str]) -> str:
    return ", ".join(f"{n} {outcome}" for outcome, n in Counter(outcomes.values()).most_common())


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--impl", choices=("pdfminer_rs", "original"), default="pdfminer_rs")
    parser.add_argument("--suite", nargs="+", choices=SUITES, default=list(SUITES))
    parser.add_argument("--upstream", type=Path, default=UPSTREAM)
    parser.add_argument("--python-path", type=Path, default=PACKAGE)
    parser.add_argument("extra", nargs="*", help="passed on to pytest")
    args = parser.parse_args()
    sys.stdout.reconfigure(errors="backslashreplace")  # type: ignore[union-attr]

    broken = False
    for suite in args.suite:
        root = args.upstream / suite
        expected = run_suite(root, "original", args.python_path, args.extra)["outcomes"]
        print(f"{suite}: original: {describe(expected)}", flush=True)
        for test, outcome in expected.items():
            if outcome not in ("passed", "skipped"):
                print(f"  {outcome} on the original: {test}")
        if args.impl == "original":
            continue
        result = run_suite(root, "pdfminer_rs", args.python_path, args.extra)
        outcomes = result["outcomes"]
        print(f"{suite}: pdfminer_rs:   {describe(outcomes)}")
        for module, stats in result["stats"].items():
            print(f"  {module}: {stats}")
        worse = [t for t, o in expected.items() if o == "passed" and outcomes.get(t) != "passed"]
        for test in worse:
            print(f"  {outcomes.get(test, 'not run')} only on pdfminer_rs: {test}")
        if worse:
            broken = True
            print(result["output"][-6000:])
    sys.exit(broken)


if __name__ == "__main__":
    main()
