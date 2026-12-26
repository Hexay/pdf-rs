"""Draws docs/images/speedup.svg from the benchmark table in README.md.

Usage: python tools/speedup_chart.py
"""

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROW = re.compile(r"^\| (\S+) \| `?([^`|]+?)`? \| ([\d.]+) s \| ([\d.]+) s \| (\d+)x \|$", re.M)
WIDTH, LEFT, TOP, BAR, GAP, GROUP = 720, 128, 88, 16, 3, 50
SANS = "system-ui,-apple-system,Segoe UI,Helvetica,Arial,sans-serif"
MONO = "ui-monospace,SFMono-Regular,Menlo,Consolas,monospace"
FONTS = {
    "title": f"600 15px {SANS}",
    "call": f"600 13px {SANS}",
    "note": f"13px {SANS}",
    "time": f"13px {MONO}",
    "fast": f"600 13px {MONO}",
}
# class: (light, dark)
COLORS = {
    "title": ("#0b0b0b", "#f0efec"),
    "call": ("#0b0b0b", "#f0efec"),
    "fast": ("#0b0b0b", "#f0efec"),
    "note": ("#52514e", "#c3c2b7"),
    "time": ("#52514e", "#c3c2b7"),
    "ours": ("#2a78d6", "#3987e5"),
    "original": ("#898781", "#6e6d68"),
    "axis": ("#c3c2b7", "#383835"),
}


def style() -> str:
    def rules(mode: int) -> str:
        return "".join(f".{name}{{fill:{pair[mode]}}}" for name, pair in COLORS.items())

    fonts = "".join(f".{name}{{font:{font}}}" for name, font in FONTS.items())
    return f"<style>{fonts}{rules(0)}@media (prefers-color-scheme:dark){{{rules(1)}}}</style>"


def text(kind: str, x: float, y: float, content: str) -> str:
    return f'<text class="{kind}" x="{x:.1f}" y="{y}">{content}</text>'


def bar(kind: str, y: float, width: float) -> str:
    """Square at the baseline, rounded at the data end."""
    r = min(4, width / 2)
    return (
        f'<path class="{kind}" d="M{LEFT} {y}h{width - r:.1f}a{r:.1f} {r:.1f} 0 0 1 {r:.1f} {r:.1f}'
        f'v{BAR - 2 * r:.1f}a{r:.1f} {r:.1f} 0 0 1 -{r:.1f} {r:.1f}h-{width - r:.1f}z"/>'
    )


def chart(rows: list[tuple[str, ...]]) -> str:
    height = TOP + GROUP * len(rows)
    scale = (WIDTH - LEFT - 72) / max(float(original) for _, _, original, _, _ in rows)
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" '
        f'height="{height}" role="img" aria-label="CPU time of the original libraries and pdfminer-rs">',
        style(),
        text("title", 0, 20, "Same calls, same output, less time"),
        text("note", 0, 40, "CPU time for seven real documents. Lower is better."),
        '<rect class="original" y="56" width="12" height="12" rx="2"/>',
        text("note", 18, 67, "original library"),
        '<rect class="ours" x="130" y="56" width="12" height="12" rx="2"/>',
        text("note", 148, 67, "pdfminer-rs"),
        f'<rect class="axis" x="{LEFT - 1}" y="{TOP - 4}" width="1" height="{height - TOP - 7}"/>',
    ]
    for i, (library, call, original, ours, speedup) in enumerate(rows):
        y = TOP + GROUP * i
        second = y + BAR + GAP
        slow, fast = float(original) * scale, float(ours) * scale
        parts += [
            text("call", 0, y + 13, call),
            text("note", 0, second + 12, library),
            bar("original", y, slow),
            text("time", LEFT + slow + 8, y + 12.5, f"{original} s"),
            bar("ours", second, fast),
            text("fast", LEFT + fast + 8, second + 12.5, f"{ours} s ({speedup}x faster)"),
        ]
    return "\n".join([*parts, "</svg>"]) + "\n"


def main() -> None:
    rows = ROW.findall((ROOT / "README.md").read_text(encoding="utf-8"))
    path = ROOT / "docs/images/speedup.svg"
    path.write_text(chart(rows), encoding="utf-8", newline="\n")
    print(path, len(rows), "calls")


if __name__ == "__main__":
    main()
