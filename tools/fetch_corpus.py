"""Collect the parity corpus: PDFs from upstream, public test suites and the web.

Usage: python -I tools/fetch_corpus.py [--corpus DIR] [--upstream DIR] [--only SOURCE ...]

Files land in <corpus>/files/<source>/<sha256[:12]>-<name>, one per distinct content, and
<corpus>/manifest.json lists hash, size, path, source and every origin. Sources already in the
manifest are skipped unless named with --only. Downloads are only ever copied and hashed.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import urllib.request
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HARNESS = Path(__file__).resolve().parents[1] / "tests/parity"
sys.path[:0] = [str(HARNESS), str(HARNESS.parent / "diff")]

from paths import UPSTREAM  # noqa: E402
from store import default_corpus  # noqa: E402

URL_LIST = HARNESS / "corpus_urls.txt"
MAX_TOTAL = 2_000_000_000
MAX_FILE = 100_000_000
USER_AGENT = "Mozilla/5.0 (compatible; pdf-corpus-fetch/1.0)"

# name -> (repository, sparse patterns, keep one file in N)
REPOSITORIES = {
    "pdfjs": ("https://github.com/mozilla/pdf.js", ["/test/pdfs/*.pdf"], 1),
    "pypdf-samples": ("https://github.com/py-pdf/sample-files", ["*.pdf"], 1),
    "pdfium": ("https://pdfium.googlesource.com/pdfium", ["/testing/resources/**/*.pdf"], 1),
    "verapdf": ("https://github.com/veraPDF/veraPDF-corpus", ["*.pdf"], 5),
}


def is_candidate(data: bytes) -> bool:
    """Malformed PDFs are welcome; LFS pointers and HTML error pages are not PDFs at all."""
    head = data[:1024].lstrip().lower()
    return not head.startswith((b"version https://git-lfs", b"<!doctype", b"<html"))


class Corpus:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.manifest = root / "manifest.json"
        self.entries: dict[str, dict] = {}
        self.problems: list[str] = []
        if self.manifest.exists():
            saved = json.loads(self.manifest.read_text(encoding="utf-8"))
            self.entries = {e["sha256"]: e for e in saved["files"]}

    @property
    def total(self) -> int:
        return sum(e["size"] for e in self.entries.values())

    def has_source(self, source: str) -> bool:
        return any(e["source"] == source for e in self.entries.values())

    def add(self, source: str, origin: str, name: str, data: bytes, category: str = "") -> None:
        if not is_candidate(data):
            self.problems.append(f"not a PDF: {origin}")
            return
        sha = hashlib.sha256(data).hexdigest()
        if sha in self.entries:
            origins = self.entries[sha]["origins"]
            if origin not in origins:
                origins.append(origin)
            return
        if len(data) > MAX_FILE or self.total + len(data) > MAX_TOTAL:
            self.problems.append(f"over the size limit: {origin}")
            return
        stem = re.sub(r"[^A-Za-z0-9._-]+", "_", Path(name).name.removesuffix(".pdf"))[:60]
        path = Path("files") / source / f"{sha[:12]}-{stem or 'file'}.pdf"
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_bytes(data)
        entry = {"sha256": sha, "size": len(data), "path": path.as_posix(), "source": source}
        if category:
            entry["category"] = category
        self.entries[sha] = {**entry, "origins": [origin]}

    def save(self) -> None:
        files = sorted(self.entries.values(), key=lambda e: e["path"])
        text = json.dumps({"files": files}, indent=1, ensure_ascii=False)
        self.root.mkdir(parents=True, exist_ok=True)
        self.manifest.write_text(text, encoding="utf-8")


def pdfs_under(root: Path) -> list[Path]:
    return sorted(
        p
        for p in root.rglob("*")
        if p.suffix.lower() == ".pdf" and p.is_file() and not p.is_symlink()
    )


def _force_remove(function, path, _error) -> None:  # noqa: ANN001
    os.chmod(path, stat.S_IWRITE)
    function(path)


def remove_tree(path: Path) -> None:
    if path.exists():
        shutil.rmtree(path, onexc=_force_remove)


def clone(url: str, patterns: list[str], target: Path) -> str:
    """Shallow, blobless, sparse clone with hooks and LFS downloads off. Returns the commit."""
    remove_tree(target)
    env = {**os.environ, "GIT_LFS_SKIP_SMUDGE": "1", "GIT_TERMINAL_PROMPT": "0"}
    safe = ["-c", "core.longpaths=true", "-c", "core.hooksPath=/dev/null"]

    def git(*args: str, **kwargs: object) -> str:
        done = subprocess.run(
            ["git", *safe, *args], env=env, check=True, stdout=subprocess.PIPE, text=True, **kwargs
        )
        return done.stdout.strip()

    git("clone", "-q", "--depth=1", "--filter=blob:none", "--no-checkout", url, str(target))
    at = ["-C", str(target)]
    git(*at, "sparse-checkout", "set", "--no-cone", "--stdin", input="\n".join(patterns))
    git(*at, "checkout", "-q")
    return git(*at, "rev-parse", "HEAD")


def add_upstream(corpus: Corpus, upstream: Path) -> None:
    for path in pdfs_under(upstream):
        relative = path.relative_to(upstream).as_posix()
        corpus.add("upstream", f"upstream/{relative}", path.name, path.read_bytes())


def add_repository(corpus: Corpus, name: str) -> None:
    url, patterns, keep_one_in = REPOSITORIES[name]
    checkout = corpus.root / "_checkout" / name
    commit = clone(url, patterns, checkout)
    for path in pdfs_under(checkout):
        relative = path.relative_to(checkout).as_posix()
        if int(hashlib.sha256(relative.encode()).hexdigest(), 16) % keep_one_in == 0:
            corpus.add(name, f"{url}@{commit}:{relative}", path.name, path.read_bytes())
    remove_tree(checkout)


def web_documents() -> Iterator[tuple[str, str]]:
    for line in URL_LIST.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            category, url = line.split()
            yield category, url


def download(url: str) -> bytes | Exception:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=90) as response:  # noqa: S310
            return response.read(MAX_FILE + 1)
    except Exception as e:  # noqa: BLE001
        return e


def add_web(corpus: Corpus) -> None:
    documents = list(web_documents())
    with ThreadPoolExecutor(6) as pool:
        results = pool.map(download, [url for _, url in documents])
        for (category, url), data in zip(documents, results, strict=True):
            if isinstance(data, Exception):
                corpus.problems.append(f"{url}: {type(data).__name__}: {data}")
            elif not data[:1024].lstrip().startswith(b"%PDF"):
                corpus.problems.append(f"{url}: answer is not a PDF")
            else:
                corpus.add("web", url, url.rsplit("/", 1)[1], data, category)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, default=None)
    parser.add_argument("--upstream", type=Path, default=UPSTREAM)
    parser.add_argument("--only", nargs="+", choices=["upstream", *REPOSITORIES, "web"])
    args = parser.parse_args()

    corpus = Corpus((args.corpus or default_corpus()).resolve())
    for source in args.only or ["upstream", *REPOSITORIES, "web"]:
        if not args.only and corpus.has_source(source):
            continue
        print(f"fetching {source}", flush=True)
        try:
            if source == "upstream":
                add_upstream(corpus, args.upstream)
            elif source == "web":
                add_web(corpus)
            else:
                add_repository(corpus, source)
        except subprocess.CalledProcessError as e:
            corpus.problems.append(f"{source}: {e}")
        corpus.save()
    remove_tree(corpus.root / "_checkout")

    for problem in corpus.problems:
        print("skipped", problem)
    counts: dict[str, list[int]] = {}
    for entry in corpus.entries.values():
        counts.setdefault(entry["source"], []).append(entry["size"])
    for source, sizes in sorted(counts.items()):
        print(f"{source:15} {len(sizes):5} files {sum(sizes) / 1e6:8.1f} MB")
    print(f"{'total':15} {len(corpus.entries):5} files {corpus.total / 1e6:8.1f} MB")


if __name__ == "__main__":
    main()
