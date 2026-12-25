"""lbm_engine.py -- display-independent color-cycling engine.

Loads an IFF LBM (PBM or ILBM), an lbmtool .json, or a Living Worlds scene .js
(base image + time-of-day palettes + timeline) and renders frames as numpy arrays.
No windowing code here: a backend (preview window now, Wayland layer-shell later)
just calls Engine.render(secs_of_day, anim_seconds) and shows the result.

Deps: numpy; json5 only for scene .js files.
"""

import json, pathlib, struct
import numpy as np

RATE_DIV = 280  # a cycle with rate R advances R/280 palette steps per second
DAY = 86400


class Pal:
    def __init__(self, colors, cycles):
        c = np.zeros((256, 3), np.uint8)
        a = np.array(colors, dtype=np.uint8).reshape(-1, 3)[:256]
        c[: len(a)] = a
        self.colors = c
        self.cycles = [
            tuple(int(v) for v in cy) for cy in cycles
        ]  # (rate, flags, low, high)


class Scene:
    def __init__(self, name, px, base, palettes=None, timeline=None):
        self.name, self.px, self.base = name, px, base
        self.h, self.w = px.shape
        self.palettes = palettes or {}
        self.timeline = sorted(
            (int(s), n) for s, n in (timeline or {}).items() if n in self.palettes
        )


# ---------------- loading ----------------
def _unpack(b, p, n):  # IFF ByteRun1
    out = bytearray()
    try:
        while len(out) < n:
            c = b[p]
            p += 1
            if c < 128:
                out += b[p : p + c + 1]
                p += c + 1
            elif c > 128:
                out += bytes([b[p]]) * (257 - c)
                p += 1
    except IndexError:
        raise ValueError("truncated BODY")
    return bytes(out[:n]), p


def parse_lbm(data, name="lbm"):
    if data[:4] != b"FORM":
        raise ValueError("not an IFF file")
    kind = data[8:12]
    if kind not in (b"PBM ", b"ILBM"):
        raise ValueError(f"unsupported IFF form {kind!r}")
    p, hd, colors, cycles, body = 12, None, [], [], None
    while p + 8 <= len(data):
        cid, n = data[p : p + 4], struct.unpack(">I", data[p + 4 : p + 8])[0]
        s = p + 8
        if cid == b"BMHD":
            w, h = struct.unpack(">HH", data[s : s + 4])
            hd = (w, h, data[s + 8], data[s + 9], data[s + 10])
        elif cid == b"CMAP":
            colors = np.frombuffer(data[s : s + n - n % 3], np.uint8).reshape(-1, 3)
        elif cid == b"CRNG":
            _, rate, flags, lo, hi = struct.unpack(">HHHBB", data[s : s + 8])
            cycles.append((rate, flags, lo, hi))
        elif cid == b"BODY":
            body = s
        p = s + n + (n & 1)
    if hd is None or body is None:
        raise ValueError("missing BMHD or BODY")
    w, h, planes, mask, cmp_ = hd
    q = body

    def rd(n):
        nonlocal q
        if cmp_ == 1:
            r, q = _unpack(data, q, n)
            return r
        r = data[q : q + n]
        q += n
        return r

    px = np.zeros((h, w), np.uint8)
    if kind == b"PBM ":
        rb = w + (w & 1)
        for y in range(h):
            px[y] = np.frombuffer(rd(rb), np.uint8)[:w]
    else:
        bpr = ((w + 15) >> 4) * 2
        nr = planes + (1 if mask == 1 else 0)
        shifts = np.arange(planes, dtype=np.uint8)[:, None]
        for y in range(h):
            pl = np.stack([np.frombuffer(rd(bpr), np.uint8) for _ in range(nr)])[
                :planes
            ]
            bits = np.unpackbits(pl, axis=1)[:, :w]
            px[y] = (bits << shifts).sum(axis=0).astype(np.uint8)
    return Scene(name, px, Pal(colors, cycles))


def _cyc(lst):
    return [(c["rate"], c.get("reverse", 0), c["low"], c["high"]) for c in (lst or [])]


def scene_from_dict(o, name):
    if "base" in o:  # Living Worlds scene
        b = o["base"]
        px = np.array(b["pixels"], np.uint8).reshape(b["height"], b["width"])
        base_pal = Pal(b["colors"], _cyc(b.get("cycles")))
        # Timeline palettes often use Mac QuickDraw CLUT convention (0=white, 255=black),
        # whereas base.colors and pixels follow PC DeluxePaint (0=black, 255=white).
        inv_base = (base_pal.colors[0].tolist() == [0, 0, 0]) and (
            base_pal.colors[255].tolist() == [255, 255, 255]
        )
        pals = {}
        for k, v in o.get("palettes", {}).items():
            pal = Pal(v["colors"], _cyc(v.get("cycles")))
            if (
                inv_base
                and pal.colors[0].tolist() == [255, 255, 255]
                and pal.colors[255].tolist() == [0, 0, 0]
            ):
                pal.colors[0] = base_pal.colors[0]
                pal.colors[255] = base_pal.colors[255]
            pals[k] = pal
        return Scene(name, px, base_pal, pals, o.get("timeline"))
    px = np.array(o["pixels"], np.uint8).reshape(
        o["height"], o["width"]
    )  # lbmtool json
    return Scene(name, px, Pal(o["colors"], _cyc(o.get("cycles"))))


def load_bundle(p):
    """Scene from a scene2bundle.py directory (plain numpy, no json5)."""
    m = json.loads((p / "scene.json").read_text())
    w, h = m["width"], m["height"]
    px = np.frombuffer((p / "indices.bin").read_bytes(), np.uint8).reshape(h, w)
    order = m["palette_order"]
    raw = np.frombuffer((p / "palettes.bin").read_bytes(), np.uint8).reshape(
        len(order), 256, 3
    )
    pals = {
        n: Pal(
            raw[i],
            [
                (c["rate"], c["flags"], c["low"], c["high"])
                for c in m["palettes"][n]["cycles"]
            ],
        )
        for i, n in enumerate(order)
    }
    base = pals.pop("base")
    return Scene(m["name"], px, base, pals, {s: n for s, n in m["timeline"]})


def load(path):
    p = pathlib.Path(path)
    if p.is_dir():
        return load_bundle(p)
    suf = p.suffix.lower()
    if suf == ".js":
        import json5

        s = p.read_text()
        return scene_from_dict(json5.loads(s[s.index("(") + 1 : s.rindex(")")]), p.stem)
    if suf == ".json":
        return scene_from_dict(json.loads(p.read_text()), p.stem)
    return parse_lbm(p.read_bytes(), p.stem)


# ---------------- engine ----------------
class Engine:
    def __init__(self, scene, blend=0.0):
        self.s, self.blend, self.tl = scene, float(blend), scene.timeline
        self.label = "base"

    w = property(lambda self: self.s.w)
    h = property(lambda self: self.s.h)

    def _bracket(self, secs):
        """(start, name, next_start, next_name) around secs; start may be <0, next_start may be >DAY."""
        tl = self.tl
        i = max((k for k, (s, _) in enumerate(tl) if s <= secs), default=None)
        if i is None:
            s0, n0, j = tl[-1][0] - DAY, tl[-1][1], 0
        else:
            (s0, n0), j = tl[i], (i + 1) % len(tl)
        s1, n1 = tl[j]
        if s1 < s0:
            s1 += DAY
        return s0, n0, s1, n1

    def palette_at(self, secs):
        """-> (colors (256,3) uint8, cycles, label)"""
        if not self.tl:
            return self.s.base.colors, self.s.base.cycles, "base"
        secs %= DAY
        s0, n0, s1, n1 = self._bracket(secs)
        p0 = self.s.palettes[n0]
        span = s1 - s0
        if self.blend > 0 and n0 != n1 and span > 0:
            f = min(max((secs - s0) / span, 0.0), 1.0)
            if f > 0.0:
                p1 = self.s.palettes[n1]
                col = np.rint(p0.colors * (1 - f) + p1.colors * f).astype(np.uint8)
                return col, (p1 if f >= 0.5 else p0).cycles, f"{n0}>{n1} {f:.0%}"
        return p0.colors, p0.cycles, n0

    def palette(self, secs=0.0, t=0.0):
        """Current 256-entry palette after cycling -> ((256,3) uint8, label). Cheap: no per-pixel work."""
        colors, cycles, self.label = self.palette_at(secs)
        cur = colors.copy()
        for rate, flags, lo, hi in cycles:
            if rate <= 0 or hi <= lo:
                continue
            size = hi - lo + 1
            off = int(t * rate / RATE_DIV) % size
            if flags & 2:
                off = (size - off) % size
            cur[lo : hi + 1] = np.roll(colors[lo : hi + 1], off, axis=0)
        return cur, self.label

    def render(self, secs=0.0, t=0.0):
        """secs: time of day (palette choice). t: animation seconds (cycle phase). -> (h,w,3) uint8"""
        return self.palette(secs, t)[0][self.s.px]


def to_bgra(rgb):
    """(h,w,3) RGB -> (h,w,4) BGRA bytes layout = Wayland wl_shm ARGB8888 on little-endian."""
    out = np.empty(rgb.shape[:2] + (4,), np.uint8)
    out[..., 0], out[..., 1], out[..., 2], out[..., 3] = (
        rgb[..., 2],
        rgb[..., 1],
        rgb[..., 0],
        255,
    )
    return out
