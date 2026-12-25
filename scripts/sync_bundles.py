#!/usr/bin/env python3
"""sync_bundles.py -- scan lbm_js/ and generate any missing bundles."""

import argparse
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from scene2bundle import sync_dir  # noqa: E402


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--src", default=str(ROOT / "lbm_js"), help="source .js dir")
    ap.add_argument("--out", default=str(ROOT / "bundles"), help="bundles output root")
    ap.add_argument("--force", action="store_true", help="overwrite existing bundles")
    args = ap.parse_args()

    res = sync_dir(args.src, args.out, force=args.force)
    for p in res["created"]:
        print(f"created: {p}")
    for p in res["skipped_existing"]:
        print(f"skipped (exists): {p}")
    for p in res["skipped_invalid"]:
        print(f"skipped (invalid): {p}")
    for p in res["failed"]:
        print(f"failed: {p}")

    return 1 if res["failed"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
