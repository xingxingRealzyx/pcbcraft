"""Compare desktop themes when all three repositories are checked out together.

Run with python3 tools/check_suite_appearance.py. Each product can still be built
and used offline without sibling repositories.
"""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APPS = [ROOT.parent / app / "ui" for app in ("arraycraft", "emcraft")]


def palette(file):
    css = file.read_text(encoding="utf-8")
    themes = {}
    for selector in (":root", ":root[data-theme='dark']"):
        block = re.search(re.escape(selector) + r"\s*\{([^}]+)\}", css)
        if not block:
            raise ValueError(f"{file} missing {selector}")
        props = re.findall(r"([\w-]+)\s*:\s*([^;]+);", block[1])
        themes[selector] = {key: value.strip() for key, value in props}
    return themes


def check():
    base = palette(ROOT / "frontend/src/workbench.css")
    for directory in APPS:
        actual = palette(directory / "appearance.css")
        for mode, tokens in base.items():
            for name, value in tokens.items():
                if actual[mode].get(name) != value:
                    raise ValueError(f"{directory}: {mode} {name} must match {value}")
    for filename in ("appearance.css", "appearance.js"):
        if (APPS[0] / filename).read_bytes() != (APPS[1] / filename).read_bytes():
            raise ValueError(f"Desktop preference controls diverged in {filename}")
    print("PCBCraft, ArrayCraft and EMCraft desktop palettes and shared controls agree.")


if __name__ == "__main__":
    check()
