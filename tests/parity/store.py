"""The corpus manifest and the oracle cache, one JSON file per document under corpus/oracle/.

Layout of an oracle file: {"version", "platform", "groups": {group: {variant: result}}}.
A result is {"sections": {section: {unit: digest}}, "seconds"} or {"failure": reason}. Variants
"shuffled" and "creation" are stored as "same" when they equal "original".
"""

import hashlib
import json
import os
import subprocess
from importlib.metadata import version
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
LIBRARIES = ("pdfminer.six", "pdfplumber", "markitdown")
SAME = "same"


def default_corpus() -> Path:
    """The main checkout's corpus/, also when run from a linked worktree."""
    if "PARITY_CORPUS" in os.environ:
        return Path(os.environ["PARITY_CORPUS"])
    common = subprocess.run(
        ["git", "-C", str(HERE), "rev-parse", "--path-format=absolute", "--git-common-dir"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    return Path(common).parent / "corpus"


def oracle_version() -> str:
    """Changes with anything that defines the stored digests."""
    state = hashlib.blake2b(digest_size=6)
    for name in ("apis.py", "canon.py", "variants.py"):
        state.update((HERE / name).read_bytes().replace(b"\r\n", b"\n"))
    state.update(" ".join(version(name) for name in LIBRARIES).encode())
    return state.hexdigest()


class Store:
    def __init__(self, corpus: Path) -> None:
        self.corpus = corpus
        self.version = oracle_version()
        manifest = json.loads((corpus / "manifest.json").read_text(encoding="utf-8"))
        self.files: list[dict[str, Any]] = manifest["files"]

    def select(self, patterns: list[str], sample: int = 1) -> list[dict[str, Any]]:
        """Files whose path, hash or origin contains one of the patterns; every Nth of them."""
        chosen = [
            f
            for f in self.files
            if not patterns
            or any(p in text for p in patterns for text in (f["path"], f["sha256"], *f["origins"]))
        ]
        return sorted(chosen, key=lambda f: f["sha256"])[::sample]

    def path(self, entry: dict[str, Any]) -> Path:
        return self.corpus / entry["path"]

    def _oracle_path(self, entry: dict[str, Any]) -> Path:
        return self.corpus / "oracle" / f"{entry['sha256'][:32]}.json"

    def load_oracle(self, entry: dict[str, Any]) -> dict[str, Any]:
        """The cached groups; empty when missing or made by another version of the harness."""
        try:
            saved = json.loads(self._oracle_path(entry).read_text(encoding="utf-8"))
        except FileNotFoundError:
            return {}
        return saved["groups"] if saved["version"] == self.version else {}

    def save_oracle(self, entry: dict[str, Any], groups: dict[str, Any], platform: str) -> None:
        path = self._oracle_path(entry)
        path.parent.mkdir(parents=True, exist_ok=True)
        value = {"version": self.version, "platform": platform, "groups": groups}
        temporary = path.with_suffix(".tmp")
        temporary.write_text(json.dumps(value, separators=(",", ":")), encoding="utf-8")
        temporary.replace(path)


def variant_result(group: dict[str, Any], variant: str) -> dict[str, Any]:
    result = group.get(variant, SAME)
    return group["original"] if result == SAME else result
