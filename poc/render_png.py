#!/usr/bin/env python3
"""PoC: render a Living Worlds scene as a still PNG for a given time of day.

  render_at.py SCENE.js --time 18:30 -o dusk.png
  render_at.py SCENE.js --palette vw5k -o noon.png
  render_at.py SCENE.js --list

Picks the palette the timeline assigns to that time, maps the shared pixel
indices through it, and writes a PNG. No cycling, no blending between palettes
(yet) -- one frame, one palette. Standalone: needs only json5; PNG is written with the stdlib.
"""

import argparse, pathlib, struct, sys, zlib

try:
    import json5
except ImportError:
    sys.exit(
        "missing dependency: pip install json5   (or: sudo pacman -S python-json5)"
    )


def load_scene(path):
    s = pathlib.Path(path).read_text()
    return json5.loads(
        s[s.index("(") + 1 : s.rindex(")")]
    )  # data only, nothing executed


def pick(entries, secs):
    """entries: [(seconds, palette)] sorted. Latest at/before secs; wraps past midnight."""
    cur = None
    for s, v in entries:
        if s <= secs:
            cur = v
    return cur if cur is not None else entries[-1][1]


def write_png(path, w, h, rgb_rows):
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    raw = b"".join(b"\0" + r for r in rgb_rows)  # filter type 0 per row
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )
    pathlib.Path(path).write_bytes(png)


def parse_time(s):
    try:
        hh, mm = s.split(":")[:2]
        hh, mm = int(hh), int(mm)
        assert 0 <= hh < 24 and 0 <= mm < 60
        return hh * 3600 + mm * 60
    except Exception:
        sys.exit(f"bad --time {s!r}, expected HH:MM (24h)")


def fmt(sec):
    return f"{sec // 3600:02d}:{sec % 3600 // 60:02d}"


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    ap.add_argument("scene")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--time", help="HH:MM, 24h")
    g.add_argument("--palette", help="palette name, e.g. vw5k (skips the timeline)")
    g.add_argument("--list", action="store_true", help="show the timeline and exit")
    ap.add_argument("-o", "--out", default="scene.png")
    a = ap.parse_args()

    sc = load_scene(a.scene)
    base, pals = sc["base"], sc["palettes"]
    tl = sorted((int(k), v) for k, v in sc["timeline"].items())

    if a.list:
        for s, v in tl:
            print(f"{fmt(s)}  {v}")
        return

    if a.palette:
        if a.palette not in pals:
            sys.exit(
                f"unknown palette {a.palette!r}; available: {', '.join(sorted(pals))}"
            )
        name, colors = a.palette, pals[a.palette]["colors"]
    elif a.time:
        name = pick(tl, parse_time(a.time))
        colors = pals[name]["colors"]
    else:
        name, colors = "base", base["colors"]

    w, h, pix = base["width"], base["height"], base["pixels"]
    lut = [bytes(c) for c in colors]
    rows = [b"".join(lut[i] for i in pix[y * w : (y + 1) * w]) for y in range(h)]
    write_png(a.out, w, h, rows)
    print(f"{a.out}: {w}x{h}, palette {name}" + (f" (for {a.time})" if a.time else ""))


if __name__ == "__main__":
    main()
