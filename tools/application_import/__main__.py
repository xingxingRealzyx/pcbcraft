"""Create unreviewed PCBCraft application candidates from local source material."""

import argparse
import re
import sys
from pathlib import Path
from xml.etree.ElementTree import ParseError

from .common import destination, require


def parser():
    root = argparse.ArgumentParser(description=__doc__)
    commands = root.add_subparsers(required=True, dest="kind")
    for mode in ("pdf", "board", "annotate"):
        sub = commands.add_parser(mode)
        sub.add_argument("file", type=Path, help="evidence folder" if mode == "annotate" else "source file")
        sub.add_argument("--out", type=Path, required=True, help="new local folder")
        if mode == "annotate":
            sub.add_argument("--annotations", type=Path, required=True)
            continue
        sub.add_argument("--id", required=True, help="candidate identifier")
        sub.add_argument("--title")
        sub.add_argument("--source-url", help="source HTTPS URL, attribution only")
        sub.add_argument("--scope", choices=["local", "redistributable"], default="local")
        sub.add_argument("--license")
        sub.add_argument("--attribution")
        if mode == "board":
            sub.add_argument("--schematic", type=Path)
            sub.add_argument("--schematic-url")
            sub.add_argument("--anchor", help="origin of relative board coordinates, e.g. U1")
        else:
            sub.add_argument(
                "--support",
                nargs=3,
                action="append",
                metavar=("PDF", "PAGES", "HTTPS_URL"),
                default=[],
                help="additional component data sheet and page ranges",
            )
            for name in ("pages", "layout", "schematic"):
                sub.add_argument("--" + name, help="one-based page ranges, for example 1,4-8")
    return root


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        if args.kind != "annotate":
            require(re.fullmatch(r"[A-Za-z][A-Za-z0-9_\-]{0,79}", args.id), "invalid candidate id")
        if args.kind == "pdf":
            from .pdf import extract
        elif args.kind == "board":
            from .eagle import extract
        else:
            from .annotations import extract
        with destination(args.out) as folder:
            extract(args, folder)
    except (ValueError, TypeError, KeyError, OSError, ParseError, RuntimeError, OverflowError) as exc:
        print(f"application import: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
