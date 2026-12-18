#!/usr/bin/env python3
"""Split a Living Worlds scene (.js with CanvasCycle.initScene({...})) into one
LBM per time-of-day palette, plus a timeline.json for scheduling.

  base      -> pixels (shared by every palette)
  palettes  -> colors + cycles per time-of-day name
  timeline  -> {seconds_since_midnight: palette_name}

Output:  <outdir>/<scene>/<palette>.LBM   and   <outdir>/<scene>/timeline.json
Requires: json5  (pip install json5  /  pacman -S python-json5) and json2lbm.py alongside.
"""

import argparse, json, pathlib, sys

try:
    import json5
except ImportError:
    sys.exit(
        "missing dependency: pip install json5   (or: sudo pacman -S python-json5)"
    )
import libs.json2lbm as json2lbm


def load_scene(path):
    s = pathlib.Path(path).read_text()
    a, b = s.index("("), s.rindex(")")
    return json5.loads(s[a + 1 : b])  # data only, nothing is executed


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    ap.add_argument("inputs", nargs="+")
    ap.add_argument("-o", "--outdir", default="lbms")
    ap.add_argument("--format", choices=["pbm", "ilbm"], default="pbm")
    a = ap.parse_args()

    for f in a.inputs:
        scene = load_scene(f)
        base, pals, tl = (
            scene["base"],
            scene.get("palettes", {}),
            scene.get("timeline", {}),
        )
        name = pathlib.Path(f).stem
        out = pathlib.Path(a.outdir) / name
        out.mkdir(parents=True, exist_ok=True)

        used = sorted(set(tl.values()))
        missing = [k for k in used if k not in pals]
        if missing:
            print(
                f"warning: timeline references unknown palettes: {missing}",
                file=sys.stderr,
            )
        for key in used:
            if key not in pals:
                continue
            p = pals[key]
            js = {
                "width": base["width"],
                "height": base["height"],
                "pixels": base["pixels"],
                "colors": p["colors"],
                "cycles": p["cycles"],
                "transparentColor": 0,
            }
            (out / f"{key}.LBM").write_bytes(json2lbm.build(js, a.format, True))
        # a plain base version too, as a fallback
        js = {k: base[k] for k in ("width", "height", "pixels", "colors", "cycles")}
        js["transparentColor"] = 0
        (out / "base.LBM").write_bytes(json2lbm.build(js, a.format, True))

        entries = sorted((int(k), v) for k, v in tl.items() if v in pals)
        (out / "timeline.json").write_text(
            json.dumps(
                [{"seconds": s, "palette": v, "file": f"{v}.LBM"} for s, v in entries],
                indent=1,
            )
        )
        print(f"{f} -> {out}/  ({len(used)} palettes, {len(entries)} timeline entries)")


if __name__ == "__main__":
    main()
