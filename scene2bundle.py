#!/usr/bin/env python3
"""scene2bundle.py -- convert a Living Worlds scene .js into a GPU-ready bundle.

Bundle directory:
  indices.bin   w*h uint8 palette indices, row-major
  palettes.bin  N x 256 x 3 uint8 RGB, order = scene.json palette_order
  scene.json    sizes, raw cycle values, timeline, weather grade defaults
  hist.json     256 ints: pixel count per index

Cycle values are stored raw (rate, flags, low, high). Their interpretation
(rate/280 steps per second, flags & 2 = reverse) lives in code, not here.
"""

import argparse, json, pathlib, sys
import numpy as np
from lbm_engine import load, RATE_DIV

VERSION = 1
BUNDLE_FILES = ("indices.bin", "palettes.bin", "scene.json", "hist.json")

# Defaults only; tuned in Phase 2.
WEATHER_GRADE = {
    "clear": {"saturation": 1.0, "brightness": 1.0, "tint": [1.0, 1.0, 1.0]},
    "cloudy": {"saturation": 0.75, "brightness": 0.85, "tint": [0.92, 0.97, 1.05]},
    "rain": {"saturation": 0.55, "brightness": 0.7, "tint": [0.85, 0.93, 1.08]},
}


def _cycles(pal):
    return [
        {"rate": r, "flags": f, "low": lo, "high": hi} for r, f, lo, hi in pal.cycles
    ]


def convert(src, outdir):
    scene = load(src) if isinstance(src, (str, pathlib.Path)) else src
    if not scene.palettes and not hasattr(scene.base, "colors"):
        raise ValueError("no palettes found")
    out = pathlib.Path(outdir)
    out.mkdir(parents=True, exist_ok=True)

    order = ["base"] + [n for n in scene.palettes if n != "base"]
    pals = {"base": scene.base, **scene.palettes}

    timeline_names = {n for _, n in scene.timeline}
    raw_tl = len(timeline_names)
    for n in timeline_names - set(scene.palettes):
        print(f"warning: timeline palette {n!r} missing", file=sys.stderr)

    (out / "indices.bin").write_bytes(np.ascontiguousarray(scene.px).tobytes())
    (out / "palettes.bin").write_bytes(
        np.stack([pals[n].colors for n in order]).astype(np.uint8).tobytes()
    )
    meta = {
        "version": VERSION,
        "name": scene.name,
        "width": scene.w,
        "height": scene.h,
        "rate_div": RATE_DIV,
        "palette_order": order,
        "palettes": {n: {"cycles": _cycles(pals[n])} for n in order},
        "timeline": [[s, n] for s, n in scene.timeline],
        "weather_grade": WEATHER_GRADE,
    }
    (out / "scene.json").write_text(json.dumps(meta, indent=1))
    hist = np.bincount(scene.px.ravel(), minlength=256).tolist()
    (out / "hist.json").write_text(json.dumps(hist))
    return out


def is_valid_scene_js(path: pathlib.Path) -> bool:
    """Return True if the file starts with CanvasCycle.initScene."""
    with open(path, "rb") as fh:
        head = fh.read(128).decode("utf-8", errors="ignore").lstrip()
    return head.startswith("CanvasCycle.initScene")


def bundle_exists(out_dir: pathlib.Path) -> bool:
    """Return True if all expected bundle files exist in out_dir."""
    return all((out_dir / f).is_file() for f in BUNDLE_FILES)


def sync_dir(
    src_dir: str | pathlib.Path = "lbm_js",
    out_root: str | pathlib.Path = "bundles",
    force: bool = False,
) -> dict[str, list[pathlib.Path]]:
    """Convert valid scene .js files in src_dir whose bundles are missing."""
    created: list[pathlib.Path] = []
    skipped_existing: list[pathlib.Path] = []
    skipped_invalid: list[pathlib.Path] = []
    failed: list[pathlib.Path] = []

    out_base = pathlib.Path(out_root)
    for js in sorted(pathlib.Path(src_dir).glob("*.js")):
        if not is_valid_scene_js(js):
            print(f"warning: skipping invalid scene {js}", file=sys.stderr)
            skipped_invalid.append(js)
            continue
        target = out_base / js.stem
        if not force and bundle_exists(target):
            skipped_existing.append(target)
            continue
        try:
            convert(js, target)
            created.append(target)
        except Exception as exc:
            print(f"error: failed to convert {js}: {exc}", file=sys.stderr)
            failed.append(js)

    return {
        "created": created,
        "skipped_existing": skipped_existing,
        "skipped_invalid": skipped_invalid,
        "failed": failed,
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("scene", nargs="?", help="scene .js file")
    ap.add_argument("-o", "--out", help="output dir (default bundles/<stem>)")
    ap.add_argument(
        "--sync",
        action="store_true",
        help="sync all valid .js scenes from --src into --out",
    )
    ap.add_argument("--src", default="lbm_js", help="source dir for --sync")
    ap.add_argument(
        "--force",
        action="store_true",
        help="re-generate existing bundles when used with --sync",
    )
    a = ap.parse_args()
    if a.sync:
        res = sync_dir(a.src, a.out or "bundles", force=a.force)
        print(
            f"created={len(res['created'])} "
            f"skipped_existing={len(res['skipped_existing'])} "
            f"skipped_invalid={len(res['skipped_invalid'])} "
            f"failed={len(res['failed'])}"
        )
        if res["failed"]:
            sys.exit(1)
        return
    if not a.scene:
        ap.error("scene is required unless --sync is set")
    out = a.out or pathlib.Path("bundles") / pathlib.Path(a.scene).stem
    print(convert(a.scene, out))


if __name__ == "__main__":
    main()
