# lbm_wall

Tools for turning a **Living Worlds** scene (Mark Ferrari's color-cycling pixel art, as
served by the Effect Games demo) into wallpapers on Linux/Wayland (Hyprland), with
time-of-day palettes.

> **Art not included.** The scenes are copyrighted by Mark J. Ferrari. These scripts only
> process files you already have for personal use. Don't redistribute the converted images.
> To support the artist, buy the official *Living Worlds* app (Pixfabrik).

## Status

| Piece | State |
|---|---|
| `render_at.py` (PoC, still image for a chosen time) | standalone; tested on synthetic scenes shaped like the real file; **not yet run on a real scene** |
| `worlds2lbm.py`, `json2lbm.py` (scene -> LBM files) | PBM output verified against Huckaby's `lbmtool`; **not yet loaded in swaybg-lbm** |
| `lbm_daynight.py` (swap wallpaper by clock) | logic tested with a stand-in binary; **not tested with swaybg-lbm** |

## How a scene file is laid out

The demo serves each scene as a `.js` file: `CanvasCycle.initScene({...})` containing

- `base`: one 640x480 image of palette indices (`pixels`), plus a default palette and cycles
- `palettes`: named alternates (e.g. `vw5k`), each a full 256-color palette plus cycle ranges
- `timeline`: `{seconds_since_midnight: palette_name}`

Time of day is therefore just a different palette over the same pixels.

## Setup

```
sudo pacman -S python-json5        # or: pip install json5
```

`render_at.py` is standalone (it only needs json5). The other scripts expect to sit in one folder.

## PoC: render a still for a given time

```
python3 render_at.py SCENE.js --list                    # show the timeline
python3 render_at.py SCENE.js --time 18:30 -o dusk.png  # palette for 18:30
python3 render_at.py SCENE.js --palette vw5k -o x.png   # a specific palette
python3 render_at.py SCENE.js -o base.png               # the scene's default palette
```

Behaviour:
- `--time HH:MM` (24h) uses the latest timeline entry at or before that time; before the
  first entry of the day it uses the last entry of the previous day.
- One frame, one palette. **No color cycling and no blending between palettes.**
- Output is an RGB PNG written with the standard library.

How to get `SCENE.js`: in the demo page, open the browser's network tab and find the
`cache/...CLRSCPT.js` request; save the response. Check that the page's terms allow what
you plan to do with it.

## Engine + preview window (step before the wallpaper backend)

`lbm_engine.py` has no display code: it loads an LBM (PBM/ILBM), an lbmtool `.json`, or a
scene `.js`, and `Engine.render(secs_of_day, anim_seconds)` returns an RGB numpy frame
(`to_bgra()` gives the layout a Wayland `wl_shm` buffer wants). `lbm_preview.py` is a thin
pygame window around it; a wallpaper backend would replace only that window.

```
sudo pacman -S python-numpy python-pygame python-json5
python3 lbm_preview.py SCENE.js                      # follow the real clock
python3 lbm_preview.py SCENE.js --time 18:30         # freeze time of day
python3 lbm_preview.py SCENE.js --time 05:00 --warp 720 --blend 1800   # a day in 2 min
python3 lbm_preview.py ~/lbms/<scene>/<palette>.LBM  # check a converted LBM
```
The window keeps the image as an 8-bit surface and only swaps the 256-color palette, redrawing
only when the palette changed. `--fps N` caps the loop rate, `--stats` prints redraws/s on exit.

Keys: space pause cycling, left/right time -/+15 min, up/down time warp, `[` `]` cycle speed,
`s` save PNG, `f` fullscreen, `q` quit. `--blend SECONDS` crossfades palettes before each
timeline change (my own approximation, not the web demo's exact blend).

Assumptions to eyeball against the web demo: cycle speed = rate/280 steps per second, and the
CRNG flags value 2 means reverse direction. If motion looks too fast/slow or backwards, those
two constants are in `lbm_engine.py`.

## Wallpaper pipeline (next stage)

```
# one LBM per palette + timeline.json
python3 worlds2lbm.py SCENE.js -o ~/lbms
# static test of one palette
swaybg-lbm/build/swaybg -i ~/lbms/<scene>/<palette>.LBM -m fit
# follow the clock
python3 lbm_daynight.py ~/lbms/<scene> --bin /path/to/swaybg-lbm/build/swaybg
```

Hyprland autostart (`hyprland.conf`):
```
exec-once = python3 /path/to/lbm_daynight.py ~/lbms/<scene> --bin /path/to/swaybg-lbm/build/swaybg
```
If swaybg-lbm rejects the files, regenerate with `--format ilbm`.

## Known limits

- swaybg-lbm's own README lists GPU rendering, smooth cycling and time-of-day shifting as
  TODO, so day/night comes from this repo's scripts, not from it.
- Palette changes are hard swaps, and the cycle animation restarts at each one. The web demo
  blends smoothly.
- PBM files with an odd width: row padding follows `lbmtool`'s convention; unverified in
  swaybg-lbm (the real scenes are 640x480, so this shouldn't matter).
- ILBM output is only checked by this repo's own decoder, not by `lbmtool`.

## Ideas for improving the PoC

1. Render a contact sheet of every timeline entry to compare palettes quickly.
2. Interpolate between two palettes at an in-between time (the web demo's blend).
3. Apply N steps of the cycle ranges to render animation frames.
4. Output a static wallpaper per time bucket for compositors that only take images
   (e.g. refresh a PNG with a timer).

5. the idea is to make it use the gpu be fast and lightweight and get info from weather to change from clear,cloudy and rain and get the time from the pc too, on systems that use wallpaper color to match the system it should give the pallete to them or make a png for them to extrac( only for the big changes small pallete changes do no need recolor)
## Scene bundles

`python3 scene2bundle.py lbm_js/may.js` writes `bundles/may/` (indices.bin, palettes.bin, scene.json, hist.json). The bundle is the main format; `libs/worlds2lbm.py` LBM export stays as a side output. `lbm_preview.py` accepts a bundle directory. Tests: `python3 -m unittest tests.test_bundle` (about 50 s, json5 parsing).

## Rust renderer (`lbm_wall`)

> **Art not included.** Living Worlds scenes are copyrighted by Mark J. Ferrari. Tools only process `.js` files you already have for personal use; do not redistribute converted art or bundles.

### Build

```bash
cargo build --offline --release -p lbm_wall
```

### Convert a scene & configure

```bash
python3 scene2bundle.py lbm_js/may.js
mkdir -p ~/.config/lbm_wall
cp config.example.toml ~/.config/lbm_wall/config.toml
```

### Preview window (any desktop)

```bash
target/release/lbm_wall --window --stats bundles/may
```

Controls:
- `Space`: pause / resume
- `Left` / `Right`: time `-30m` / `+30m` (`Shift` for `±5m`)
- `Up` / `Down`: time warp (`2x` / `/2`)
- `[` / `]`: cycle speed (`/2` / `2x`)
- `1` / `2` / `3` / `0` / `W`: clear / cloudy / rain / auto / cycle weather
- `B`: toggle smooth vs discrete color cycling
- `M`: cycle scale mode (`cover` / `fit` / `integer`)
- `N`: cycle filter (`nearest` / `sharp-bilinear` / `smooth`)
- `F`: toggle bar fill (`blur` / `black`)
- `PageUp` / `PageDown`: `offset_y` ±0.05 (`Home` / `End` for `offset_x`)
- `P`: toggle slow vertical pan (`cover` mode)
- `R`: toggle procedural rain overlay
- `Q` / `Esc`: quit

### Hyprland wallpaper mode (multi-monitor layer-shell)

```ini
# hyprland.conf
exec-once = /path/to/lbm_wall --config ~/.config/lbm_wall/config.toml
```

Optional flags: `--output DP-1`, `--scale-mode fit`, `--filter sharp-bilinear`, `--fill blur`, `--pan slow`, `--rain-overlay`, `--fps 30`.

### Control socket (`$XDG_RUNTIME_DIR/lbm_wall.sock`, mode 0600)

```bash
lbm_wall ctl status
lbm_wall ctl pause
lbm_wall ctl resume
lbm_wall ctl set-scene bundles/may
lbm_wall ctl quit
```

### Idle measurement

```bash
scripts/measure.sh "$(pidof lbm_wall)" 60
```

