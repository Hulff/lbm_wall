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


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("scene", help="scene .js file")
    ap.add_argument("-o", "--out", help="output dir (default bundles/<stem>)")
    a = ap.parse_args()
    out = a.out or pathlib.Path("bundles") / pathlib.Path(a.scene).stem
    print(convert(a.scene, out))


if __name__ == "__main__":
    main()
