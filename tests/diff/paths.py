"""Where the test tools find the original projects' checkouts and the built example binaries."""

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
UPSTREAM = Path(os.environ.get("PDFMINER_RS_UPSTREAM", ROOT.parent / "upstream"))

if not UPSTREAM.is_dir():
    print(f"no checkouts at {UPSTREAM}: see docs/PARITY.md, Setup", file=sys.stderr)


def example(name: str, profile: str = "release") -> Path:
    suffix = ".exe" if sys.platform == "win32" else ""
    return ROOT / "target" / profile / "examples" / f"diff_{name}{suffix}"
