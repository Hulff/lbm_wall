#!/usr/bin/env python3
"""Convert Canvas Cycle / lbmtool JSON scenes back into IFF LBM files.

Input JSON (as produced by lbmtool / used by Canvas Cycle):
  width, height, colors [[r,g,b]...], cycles [{reverse, rate, low, high}...],
  pixels [palette index per pixel, row-major], optional transparentColor.

Output: FORM PBM  (chunky, DeluxePaint PC native)  or  FORM ILBM (planar).
"""

import argparse, json, struct, sys, pathlib


def packbits(row: bytes) -> bytes:
    """IFF ByteRun1 compression of one row."""
    out = bytearray()
    i = 0
    n = len(row)
    while i < n:
        # replicate run?
        j = i
        while j + 1 < n and row[j + 1] == row[i] and j - i < 127:
            j += 1
        run = j - i + 1
        if run >= 3:
            out += bytes([(257 - run) & 0xFF, row[i]])
            i += run
            continue
        # literal run
        k = i
        while k < n and k - i < 128:
            if k + 2 < n and row[k] == row[k + 1] == row[k + 2]:
                break
            k += 1
        if k == i:
            k = i + 1
        out += bytes([k - i - 1]) + row[i:k]
        i = k
    return bytes(out)


def chunk(cid: bytes, data: bytes) -> bytes:
    pad = b"\0" if len(data) & 1 else b""
    return cid + struct.pack(">I", len(data)) + data + pad


def build(js: dict, fmt: str, compress: bool) -> bytes:
    w, h = js["width"], js["height"]
    pix = js["pixels"]
    if len(pix) != w * h:
        sys.exit(f"pixel count {len(pix)} != {w}x{h}")
    colors = js["colors"]
    ncol = len(colors)
    transparent = js.get("transparentColor", 0) or 0

    bmhd = struct.pack(
        ">HHhhBBBBHBBhh",
        w,
        h,
        0,
        0,
        8,
        0,
        1 if compress else 0,
        0,
        transparent,
        44,
        52,
        w,
        h,
    )
    cmap = bytes(v for c in colors for v in c)
    crng = b""
    for c in js.get("cycles", []):
        rate = int(c.get("rate", 0))
        flags = int(c.get("reverse", 0))  # lbmtool stores the raw CRNG flags here
        crng += chunk(
            b"CRNG", struct.pack(">hhhBB", 0, rate, flags, c["low"], c["high"])
        )

    rows = []
    if fmt == "pbm":
        rowbytes = w + (w & 1)  # PBM rows padded to even length
        for y in range(h):
            r = bytes(pix[y * w : (y + 1) * w]) + (b"\0" if w & 1 else b"")
            rows.append(packbits(r) if compress else r)
        # note: padding byte is included in row data
    else:  # ilbm, 8 planes interleaved per row
        bpr = ((w + 15) // 16) * 2
        for y in range(h):
            line = pix[y * w : (y + 1) * w] + [0] * (bpr * 8 - w)
            out = bytearray()
            for p in range(8):
                plane = bytearray(bpr)
                for x, v in enumerate(line):
                    if (v >> p) & 1:
                        plane[x >> 3] |= 0x80 >> (x & 7)
                out += packbits(bytes(plane)) if compress else plane
            rows.append(bytes(out))
    body = b"".join(rows)

    form_type = b"PBM " if fmt == "pbm" else b"ILBM"
    inner = (
        form_type
        + chunk(b"BMHD", bmhd)
        + chunk(b"CMAP", cmap)
        + crng
        + chunk(b"BODY", body)
    )
    return b"FORM" + struct.pack(">I", len(inner)) + inner


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("inputs", nargs="+", help="scene .json files")
    ap.add_argument("-o", "--outdir", default=".")
    ap.add_argument("--format", choices=["pbm", "ilbm"], default="pbm")
    ap.add_argument("--no-compress", action="store_true")
    a = ap.parse_args()
    out = pathlib.Path(a.outdir)
    out.mkdir(parents=True, exist_ok=True)
    for f in a.inputs:
        p = pathlib.Path(f)
        js = json.loads(p.read_text())
        name = p.name
        for suf in (".json", ".JSON"):
            if name.endswith(suf):
                name = name[: -len(suf)]
        if not name.lower().endswith(".lbm"):
            name += ".lbm"
        dst = out / name
        dst.write_bytes(build(js, a.format, not a.no_compress))
        print(f"{p} -> {dst}")


if __name__ == "__main__":
    main()
