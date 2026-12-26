"""Build the extension and drop it into python/pdfminer_rs/, without installing anything.

Usage: python tools/build_native.py [--release]
"""

import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> None:
    release = "--release" in sys.argv[1:]
    env = {**os.environ, "PYO3_PYTHON": sys.executable}
    if sys.platform == "linux":
        # Otherwise it links to this Python's libpython and loads in no other version.
        env["PYO3_BUILD_EXTENSION_MODULE"] = "1"
    command = ["cargo", "build", "-p", "pdf-py", "--manifest-path", str(ROOT / "Cargo.toml")]
    subprocess.run(command + ["--release"] * release, env=env, check=True)

    crate = tomllib.loads((ROOT / "crates/pdf-py/Cargo.toml").read_text(encoding="utf-8"))
    name = crate["lib"]["name"]
    built, target = {
        "win32": (f"{name}.dll", f"{name}.pyd"),
        "darwin": (f"lib{name}.dylib", f"{name}.abi3.so"),
    }.get(sys.platform, (f"lib{name}.so", f"{name}.abi3.so"))
    target_dir = Path(env.get("CARGO_TARGET_DIR", ROOT / "target"))
    destination = ROOT / "python/pdfminer_rs" / target
    shutil.copyfile(target_dir / ("release" if release else "debug") / built, destination)
    print(destination)


if __name__ == "__main__":
    main()
