#!/usr/bin/env python3
"""lbm_preview.py -- window frontend for lbm_engine (the step before a wallpaper backend).

  lbm_preview.py PATH                      follow the real clock
  lbm_preview.py PATH --time 18:30         freeze time of day (cycling still animates)
  lbm_preview.py PATH --time 05:00 --warp 720 --blend 1800   watch a whole day in 2 min
PATH: .LBM, lbmtool .json, or a Living Worlds scene .js

The image is kept as an 8-bit surface and only its palette changes per frame (real
palette cycling); the window is redrawn only when the palette actually changed.

Keys: space pause cycling | left/right time -/+ 15 min | up/down time warp x2 / /2
      [ ] cycle speed | s save PNG | f fullscreen | q/esc quit
Deps: numpy, pygame (+ json5 for scene .js)
"""

import argparse, datetime, sys, time
import pygame
from lbm_engine import load, Engine, DAY


def hhmm(s):
    try:
        h, m = s.split(":")[:2]
        h, m = int(h), int(m)
        assert 0 <= h < 24 and 0 <= m < 60
        return h * 3600 + m * 60
    except Exception:
        sys.exit(f"bad time {s!r}, expected HH:MM")


def fmt(s):
    s = int(s) % DAY
    return f"{s // 3600:02d}:{s % 3600 // 60:02d}"


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    ap.add_argument("path")
    ap.add_argument("--time", help="start/frozen time of day, HH:MM")
    ap.add_argument(
        "--warp",
        type=float,
        help="time-of-day speed multiplier (default 1 live, 0 if --time)",
    )
    ap.add_argument(
        "--blend",
        type=float,
        default=0,
        help="seconds of palette crossfade before each timeline change",
    )
    ap.add_argument("--speed", type=float, default=1.0, help="cycle animation speed")
    ap.add_argument("--scale", type=int, default=1)
    ap.add_argument(
        "--fps",
        type=int,
        default=60,
        help="loop rate cap; redraws only happen when the palette changes",
    )
    ap.add_argument(
        "--stats", action="store_true", help="print frames/redraws per second on exit"
    )
    ap.add_argument("--max-frames", type=int, help=argparse.SUPPRESS)
    a = ap.parse_args()

    try:
        eng = Engine(load(a.path), a.blend)
    except Exception as e:
        sys.exit(f"cannot load {a.path}: {e}")
    now = datetime.datetime.now()
    secs = hhmm(a.time) if a.time else now.hour * 3600 + now.minute * 60 + now.second
    warp = a.warp if a.warp is not None else (0.0 if a.time else 1.0)
    speed, paused, t_anim = a.speed, False, 0.0
    W, H = eng.w, eng.h

    pygame.init()
    win = pygame.display.set_mode((W * a.scale, H * a.scale), pygame.RESIZABLE)
    pxbytes = eng.s.px.tobytes()  # keep alive: the surface reads from it
    surf8 = pygame.image.frombuffer(pxbytes, (W, H), "P")
    frame, last_raw, last_size, force = None, None, None, True
    loops = draws = 0
    clock = pygame.time.Clock()
    last = t0 = cap_t = time.perf_counter()
    cap_draws = 0

    while True:
        for e in pygame.event.get():
            if e.type == pygame.QUIT:
                return
            if e.type in (
                pygame.WINDOWEXPOSED,
                pygame.VIDEORESIZE,
                pygame.WINDOWSIZECHANGED,
            ):
                force = True
            if e.type != pygame.KEYDOWN:
                continue
            k = e.key
            if k in (pygame.K_ESCAPE, pygame.K_q):
                return
            elif k == pygame.K_SPACE:
                paused = not paused
            elif k == pygame.K_LEFT:
                secs = (secs - 900) % DAY
            elif k == pygame.K_RIGHT:
                secs = (secs + 900) % DAY
            elif k == pygame.K_UP:
                warp = 60.0 if warp == 0 else warp * 2
            elif k == pygame.K_DOWN:
                warp = warp / 2 if warp > 1 else 0.0
            elif k == pygame.K_LEFTBRACKET:
                speed /= 2
            elif k == pygame.K_RIGHTBRACKET:
                speed *= 2
            elif k == pygame.K_f:
                pygame.display.toggle_fullscreen()
                force = True
            elif k == pygame.K_s and frame is not None:
                pygame.image.save(frame, f"shot-{fmt(secs).replace(':', '')}.png")

        now_t = time.perf_counter()
        dt = now_t - last
        last = now_t
        if not paused:
            t_anim += dt * speed
        secs = (secs + dt * warp) % DAY
        cur, label = eng.palette(secs, t_anim)
        raw = cur.tobytes()
        size = win.get_size()
        if (
            force or raw != last_raw or size != last_size
        ):  # redraw only when something changed
            surf8.set_palette(cur.tolist())
            frame = surf8.convert()  # 8-bit -> display depth, C speed
            ww, wh = size
            sc = min(ww / W, wh / H)
            tw, th = max(1, int(W * sc)), max(1, int(H * sc))
            if (tw, th) != (W, H):
                frame = pygame.transform.scale(frame, (tw, th))
            win.fill((0, 0, 0))
            win.blit(frame, ((ww - tw) // 2, (wh - th) // 2))
            pygame.display.flip()
            last_raw, last_size, force = raw, size, False
            draws += 1
        loops += 1
        clock.tick(a.fps)

        if now_t - cap_t > 0.5:
            rate = (draws - cap_draws) / (now_t - cap_t)
            cap_t, cap_draws = now_t, draws
            pygame.display.set_caption(
                f"{eng.s.name}  {fmt(secs)}  {label}  {rate:.0f} redraws/s  warp x{warp:g}  speed x{speed:g}"
                + ("  [paused]" if paused else "")
            )
        if a.max_frames and loops >= a.max_frames:
            break
    if a.stats:
        el = time.perf_counter() - t0
        print(
            f"{loops} loops, {draws} redraws in {el:.2f}s -> {loops / el:.0f} loops/s, {draws / el:.0f} redraws/s"
        )


if __name__ == "__main__":
    main()
