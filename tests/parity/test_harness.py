"""The harness has to notice every kind of deviation: run it on a fake port with known faults.

Usage: <venv python> -m pytest -p no:cacheprovider tests/parity/test_harness.py
"""

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import compare  # noqa: E402
from canon import Canon, digest, exception  # noqa: E402
from store import Store, default_corpus  # noqa: E402

DOCUMENT = "pdfplumber/tests/pdfs/pdffill-demo.pdf"


@pytest.fixture(scope="module")
def corpus(tmp_path_factory: pytest.TempPathFactory) -> Path:
    """One small document with its own oracle, so that no test depends on the big cache."""
    root = tmp_path_factory.mktemp("corpus")
    source = Store(default_corpus())
    (entry,) = source.select([DOCUMENT])
    (root / entry["path"]).parent.mkdir(parents=True)
    shutil.copyfile(source.path(entry), root / entry["path"])
    (root / "manifest.json").write_text(json.dumps({"files": [entry]}), encoding="utf-8")
    script(root, "oracle.py", "--jobs", "1")
    return root


def script(corpus: Path, name: str, *args: str, fault: str = "") -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, "-P", str(HERE / name), "--corpus", str(corpus), *args],
        env={**os.environ, "PARITY_FAULT": fault},
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=500,
    )


def run(corpus: Path, fault: str, *args: str) -> tuple[int, str]:
    fake = ["--python-path", str(HERE / "fake"), "--jobs", "1", "--verbose"]
    done = script(corpus, "run.py", *fake, *args, fault=fault)
    assert "fault" not in done.stderr, done.stderr
    return done.returncode, done.stdout + done.stderr


def row(output: str, section: str) -> dict[str, int]:
    match = re.search(rf"^{re.escape(section)} +(.*)$", output, re.MULTILINE)
    assert match, output
    values = [0 if v == "-" else int(v) for v in match.group(1).split()]
    return dict(zip(compare.VERDICTS, values, strict=True))


def test_original_equals_itself(corpus: Path) -> None:
    done = script(corpus, "run.py", "--impl", "original", "--jobs", "1", "--verbose")
    assert done.returncode == 0, done.stdout + done.stderr
    totals = row(done.stdout, "all")
    assert totals["mismatch"] == totals["native"] == totals["fallback"] == 0
    assert totals["uncounted"] > 30


def test_faultless_port_is_native(corpus: Path) -> None:
    code, output = run(corpus, "", "--api", "miner", "plumber")
    assert code == 0, output
    assert row(output, "miner.text")["native"] == 1
    assert row(output, "miner.pages")["native"] == 1
    assert row(output, "miner.xml")["native"] == 1
    assert row(output, "plumber.words")["native"] == 1
    assert row(output, "plumber.chars")["uncounted"] == 1


def test_fallback_is_not_a_native_pass(corpus: Path) -> None:
    code, output = run(corpus, "fallback", "--api", "miner.text", "plumber")
    assert code == 0, output
    totals = row(output, "all")
    assert totals["native"] == totals["uncounted"] == totals["mismatch"] == 0
    assert totals["fallback"] > 20
    assert "fake reason" in output


def test_missing_counters_are_not_a_native_pass(corpus: Path) -> None:
    code, output = run(corpus, "silent", "--api", "miner.text")
    assert code == 0, output
    assert row(output, "miner.text")["uncounted"] == 1


@pytest.mark.parametrize(
    ("fault", "api", "expected"),
    [
        ("ulp", "miner.pages", "LTChar matrix / last digits"),
        ("type", "miner.pages", "LTChar matrix / int against float"),
        ("text", "miner.text", "miner.text: additional items"),
        ("order", "plumber", "plumber.words: content"),
        ("exception", "miner.text", "builtins.ValueError instead of a result"),
        ("exception", "miner.xml", "builtins.ValueError instead of"),
        ("warning", "miner.text", "miner.text.warnings: additional items"),
        ("crash", "miner.text", "crash instead of a result"),
        ("hang", "miner.text", "timeout instead of a result"),
        ("memory", "miner.text", "memory instead of a result"),
    ],
)
def test_fault_is_reported(corpus: Path, fault: str, api: str, expected: str) -> None:
    code, output = run(corpus, fault, "--api", api, "--timeout", "15", "--memory", "1500")
    assert code == 1, output
    assert expected in output, output


def test_failed_reruns_only_failures(corpus: Path) -> None:
    run(corpus, "text", "--api", "miner.text", "miner.pages")
    code, output = run(corpus, "", "--failed")
    assert code == 0, output
    assert "miner.pages" not in output
    assert row(output, "miner.text")["native"] == 1


def test_output_of_the_port_does_not_disturb_the_protocol(corpus: Path) -> None:
    code, output = run(corpus, "print", "--api", "miner.text")
    assert code == 0, output


def test_canonical_form_separates_what_python_separates() -> None:
    values = [1, 1.0, True, "1", b"1", None, 0.0, -0.0, (1,), [1], {"a": 1, "b": 2}]
    values += [{"b": 2, "a": 1}, 0.1 + 0.2, 0.3, float("nan"), float("inf"), "<1>", ("<", 1)]
    assert len({digest([Canon().record(v)]) for v in values}) == len(values)
    assert len({exception(ValueError("a")), exception(KeyError("a")), exception(ValueError())}) == 3


def unstable(got: str, producer: dict[str, int]) -> str:
    def result(value: str) -> dict:
        return {"sections": {"s": {"p1": value}}}

    oracle = {"original": result("a"), "shuffled": result("b"), "creation": result("c")}
    (verdict,) = compare.judge("s", {**result(got), "stats": {"s": producer}}, oracle)
    return verdict.verdict


def test_instability_excuses_only_what_the_original_did() -> None:
    assert unstable("a", {"native": 1}) == compare.NATIVE
    assert unstable("c", {"native": 1}) == compare.EXPLAINED
    assert unstable("d", {"native": 1}) == compare.MISMATCH
    assert unstable("d", {"fallback": 1}) == compare.EXPLAINED
