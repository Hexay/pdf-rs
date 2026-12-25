"""Draws docs/images/speedup-{light,dark}.svg from the benchmark table in README.md.

Usage: python tools/speedup_chart.py
"""

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROW = re.compile(r"^\| (\S+) \| `?([^`|]+?)`? \| [\d.]+ s \| [\d.]+ s \| (\d+)x \|$", re.M)
THEMES = {
    "light": {"surface": "#ffffff", "ink": "#191919", "muted": "#666666", "axis": "#c2c2c2", "bar": "#257de0"},
    "dark": {"surface": "#191919", "ink": "#efefef", "muted": "#9c9c9c", "axis": "#474747", "bar": "#338ced"},
}
WIDTH, LEFT, RIGHT, TOP, BAND, BAR = 760, 232, 64, 76, 34, 18


def bar(y: float, width: float, color: str) -> str:
    """Square at the baseline, rounded at the data end."""
    return (
        f'<path fill="{color}" d="M{LEFT} {y}h{width - 4:.1f}a4 4 0 0 1 4 4v{BAR - 8}'
        f'a4 4 0 0 1 -4 4h-{width - 4:.1f}z"/>'
    )


def chart(rows: list[tuple[str, str, int]], theme: dict[str, str]) -> str:
    height = TOP + BAND * len(rows) + 16
    scale = (WIDTH - LEFT - RIGHT) / max(speedup for *_, speedup in rows)
    ink, muted = theme["ink"], theme["muted"]
    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {height}" width="{WIDTH}" '
        f'height="{height}" role="img" aria-label="Speedup over the original library" '
        'font-family="system-ui, -apple-system, Segoe UI, Helvetica, Arial, sans-serif" font-size="14">',
        f'<rect width="{WIDTH}" height="{height}" rx="8" fill="{theme["surface"]}"/>',
        f'<text x="24" y="34" font-size="17" font-weight="600" fill="{ink}">Speedup over the original library</text>',
        f'<text x="24" y="56" font-size="13" fill="{muted}">CPU time, seven real documents. Higher is better.</text>',
    ]
    for i, (library, call, speedup) in enumerate(rows):
        y = TOP + BAND * i + (BAND - BAR) / 2
        middle, width = y + BAR / 2 + 5, speedup * scale
        parts += [
            f'<text x="24" y="{middle}" fill="{muted}">{library}</text>',
            f'<text x="{LEFT - 12}" y="{middle}" text-anchor="end" fill="{ink}">{call}</text>',
            bar(y, width, theme["bar"]),
            f'<text x="{LEFT + width + 8:.1f}" y="{middle}" font-weight="600" fill="{ink}">{speedup}x</text>',
        ]
    bottom = TOP + BAND * len(rows)
    parts.append(f'<path d="M{LEFT} {TOP}V{bottom}" stroke="{theme["axis"]}"/></svg>')
    return "\n".join(parts) + "\n"


def main() -> None:
    found = ROW.findall((ROOT / "README.md").read_text(encoding="utf-8"))
    rows = sorted(((lib, call, int(x)) for lib, call, x in found), key=lambda row: -row[2])
    for name, theme in THEMES.items():
        path = ROOT / f"docs/images/speedup-{name}.svg"
        path.write_text(chart(rows, theme), encoding="utf-8", newline="\n")
        print(path, len(rows), "bars")


if __name__ == "__main__":
    main()
