# lbm_wall

GPU-rendered **Living Worlds** color-cycling pixel-art live wallpaper daemon for Wayland (`wlr-layer-shell`, built for Hyprland), with continuous time-of-day palette blending, live weather grading, OKLab-gated desktop theme export, and multi-monitor support.

> [!IMPORTANT]
> **Art not included.** *Living Worlds* scenes are copyrighted by Mark J. Ferrari. This repository contains no scenes, images, or converted bundles. The tools only process `.js` scene files you already have for personal use—do not redistribute converted art or bundles. To support the artist, buy the official *Living Worlds* app from Pixfabrik.

## Features

- **Lightweight GPU rendering** — `wgpu` (Vulkan) + WGSL palette-indexed shader. Only a 256-color palette texture is uploaded when colors or grades change; redundant frames are skipped.
- **Time-of-day blending & color cycling** — continuous linear palette blending across the scene's 24-hour timeline with smooth fractional color cycling by default, or authentic discrete steps (`--discrete`).
- **Live weather grading & rain overlay** — grades scenes for `clear`, `cloudy`, and `rain` with smooth crossfades using Open-Meteo (via `curl`) or a read-only Ukishima cache (`~/.cache/ukishima/weather`), plus optional procedural rain streaks (`--rain-overlay`).
- **Multi-monitor Wayland wallpaper** — `wlr-layer-shell` background layer with per-output frame gating, Wayland fractional scaling (`wp-fractional-scale-v1` / `wp-viewporter`), framing modes (`cover`, `fit`, `integer`), pixel filters (`nearest`, `sharp-bilinear`, `smooth`), cached blurred or black bars (`blur`, `black`), and optional slow vertical pan (`--pan slow`).
- **Dynamic theme export** — atomically writes `current.png` and `palette.json` (`colors`, `bg`, `fg`, `weather`, `time_bucket`) and runs an optional `on_change_hook` (`$LBM_PNG`, `$LBM_PALETTE`) for tools like `wallust`, `matugen`, or `pywal`. Exports are gated by OKLab perceptual distance and time/weather bucket hysteresis so themes never flap.
- **Battery-aware power management** — reads `/sys/class/power_supply` to throttle FPS, pause, or ignore on battery.
- **Live control & thumbnails** — Unix socket IPC (`lbm_wall ctl`) for hot-swapping scenes, pause/resume, status JSON, and shutdown, plus headless PNG export (`lbm_wall thumb`).

## Requirements

- **Build & runtime**
  - Rust toolchain (edition 2021)
  - Vulkan-capable GPU driver
  - Wayland compositor with `wlr-layer-shell` (e.g., Hyprland, Sway, River); `--window` preview runs on any desktop via `winit`
  - Optional: `curl` (used for Open-Meteo weather polling)
- **Scene converter (Python 3)**
  - `numpy` and `json5` (`pip install -r requirements.txt`)
  - Optional: `pygame` (only needed for the legacy Python preview `lbm_preview.py`)

## Quick Start

### 1. Build

```bash
cargo build --release -p lbm_wall
```

Optionally install the binary into Cargo's bin directory:

```bash
cargo install --path crates/lbm_wall
```

### 2. Convert a scene

Place your personal *Living Worlds* `CanvasCycle` `.js` scene files (e.g., `...CLRSCPT.js`) in `lbm_js/` (gitignored).

Convert a single scene into `bundles/<name>/`:

```bash
python3 scene2bundle.py lbm_js/may.js
```

Or batch-convert all valid `.js` files in `lbm_js/` whose bundles are missing:

```bash
python3 scene2bundle.py --sync
# equivalent helper:
python3 scripts/sync_bundles.py
```

### 3. Preview window

```bash
target/release/lbm_wall --window --stats bundles/may
```

### 4. Configure & run on Wayland / Hyprland

```bash
mkdir -p ~/.config/lbm_wall
cp config.example.toml ~/.config/lbm_wall/config.toml
```

Edit `~/.config/lbm_wall/config.toml` to point `scene` at your bundle directory, then start it from your compositor config:

```ini
# hyprland.conf
exec-once = /path/to/lbm_wall --config ~/.config/lbm_wall/config.toml
```

## Configuration

See [config.example.toml](config.example.toml) for a complete template. By default, `lbm_wall` reads `$XDG_CONFIG_HOME/lbm_wall/config.toml` (falling back to `~/.config/lbm_wall/config.toml`). A missing file uses built-in defaults.

| Section | Purpose |
|---|---|
| `scene` | Path to the default scene bundle directory (supports leading `~/`) |
| `[weather]` | `source` (`auto`, `ukishima`, `openmeteo`, `off`), optional `lat`/`lon`, `poll_minutes` (clamped `15..=30`), `max_cache_age_minutes` |
| `[export]` | Output `dir` (`~/.cache/lbm_wall`), `min_interval_minutes` (`15`), OKLab `threshold` (`0.055`), optional `on_change_hook` |
| `[render]` | `smooth_cycle`, `fps`, `scale_mode` (`cover`, `fit`, `integer`), `offset_x`/`offset_y` (`0.0..=1.0`), `filter` (`nearest`, `sharp-bilinear`, `smooth`), `fill` (`blur`, `black`), `pan` (`off`, `slow`), `pan_period_secs`, `rain_overlay` |
| `[power]` | `on_battery` (`throttle`, `pause`, `ignore`), `battery_fps` (`1..=30`), `check_interval_secs` (min `5`) |

## CLI Reference

```text
lbm_wall [FLAGS] [BUNDLE_DIR]
lbm_wall ctl [--socket PATH] <status|pause|resume|quit|set-scene PATH>
lbm_wall thumb BUNDLE_DIR OUT.png [--time HH:MM]
```

### Main flags

| Flag | Description |
|---|---|
| `--window` | Run in a `winit` preview window instead of `wlr-layer-shell` |
| `--stats` | Print drawn/skipped frames and wakeup rate on exit (`--window`) |
| `--fps N` | Override target FPS cap (also overrides battery throttle) |
| `--output NAME` | Restrict wallpaper to a single Wayland output name |
| `--scale-mode cover\|fit\|integer` | Framing mode (default: `cover`) |
| `--offset-x F` / `--offset-y F` | Crop anchor in `0.0..=1.0` when `cover` overflows |
| `--filter nearest\|sharp-bilinear\|smooth` | Pixel scaling filter (default: `nearest`) |
| `--fill blur\|black` | Letterbox/pillarbox fill for `fit`/`integer` modes (default: `blur`) |
| `--pan off\|slow` | Gentle vertical pan in `cover` mode |
| `--pan-period SECS` | Full vertical pan cycle duration in seconds (min `10`) |
| `--discrete` | Use original discrete color-cycle steps instead of smooth blending |
| `--rain-overlay` | Enable procedural rain streaks when weather is `rain` |
| `--on-change-hook CMD` | Shell command executed after theme export |
| `--config PATH` | Path to TOML config file |
| `--socket PATH` | Override control socket path |
| `--time HH:MM` | Freeze time of day |
| `--weather clear\|cloudy\|rain` | Override weather grading |

### Control socket (`$XDG_RUNTIME_DIR/lbm_wall.sock`, mode `0600`)

```bash
lbm_wall ctl status
lbm_wall ctl pause
lbm_wall ctl resume
lbm_wall ctl set-scene /path/to/bundles/may
lbm_wall ctl quit
```

### Thumbnail export

Render a single PNG frame for a bundle without opening a window (`--time` defaults to `12:00`):

```bash
lbm_wall thumb bundles/may preview.png --time 18:30
```

## Preview Window Controls

| Key | Action |
|---|---|
| `Space` | Pause / resume |
| `Left` / `Right` | Time `-30m` / `+30m` (hold `Shift` for `±5m`) |
| `Up` / `Down` | Time warp (`2x` / `/2`) |
| `[` / `]` | Cycle speed (`/2` / `2x`) |
| `1` / `2` / `3` / `0` / `W` | `clear` / `cloudy` / `rain` / `auto` / cycle weather |
| `B` | Toggle smooth vs discrete color cycling |
| `M` | Cycle scale mode (`cover` / `fit` / `integer`) |
| `N` | Cycle filter (`nearest` / `sharp-bilinear` / `smooth`) |
| `F` | Toggle bar fill (`blur` / `black`) |
| `PageUp` / `PageDown` | Adjust vertical crop offset `offset_y` (`-0.05` / `+0.05`) |
| `Home` / `End` | Adjust horizontal crop offset `offset_x` (`-0.05` / `+0.05`) |
| `P` | Toggle slow vertical pan (`cover` mode) |
| `R` | Toggle procedural rain overlay |
| `Q` / `Esc` | Quit |

## Dynamic Theming & Hooks

In wallpaper mode, `lbm_wall` periodically evaluates the active frame's dominant palette and atomically writes to `export.dir` (default `~/.cache/lbm_wall`):

- `current.png` — rendered RGB snapshot of the current scene state
- `palette.json` — extracted hex colors plus metadata (`colors`, `bg`, `fg`, `weather`, `time_bucket`)

To avoid theme flapping, exports only fire on significant changes: a time/weather bucket change (`dawn` 05–08, `day` 08–17, `dusk` 17–20, `night` otherwise; `clear`/`cloudy`/`rain`) or a mean OKLab distance above `export.threshold` (default `0.055`), and never faster than `export.min_interval_minutes` (default `15`).

When `on_change_hook` is configured, it runs with `LBM_PNG` and `LBM_PALETTE` set (with a 10-second timeout so a slow hook cannot stall rendering):

```toml
[export]
on_change_hook = "wallust run \"$LBM_PNG\""
```

## Architecture & Project Layout

### Rust workspace

| Crate | Responsibility |
|---|---|
| `crates/lbm_core` | Pure headless logic: bundle loading, continuous timeline blending, discrete/smooth color cycling, weather grading & crossfade, framing math |
| `crates/lbm_services` | TOML config, Open-Meteo (`curl`) & read-only Ukishima weather sources, OKLab palette extraction & hysteresis gate, atomic PNG/JSON export + hook runner, Linux battery detection |
| `crates/lbm_wall` | `wgpu` + WGSL renderer, `wlr-layer-shell` multi-monitor daemon, `winit` preview window, Unix socket IPC (`ctl`), `thumb` subcommand |

### Scene bundle format

`scene2bundle.py` converts a `CanvasCycle` `.js` file into a directory containing:

- `indices.bin` — `width × height` row-major `uint8` palette indices
- `palettes.bin` — `N × 256 × 3` `uint8` RGB palettes in `palette_order`
- `scene.json` — dimensions, raw cycle parameters (`rate`, `flags`, `low`, `high`), `timeline`, and default `weather_grade`
- `hist.json` — 256-bin pixel-index histogram

### Auxiliary & legacy Python tools

- `scene2bundle.py` — converts scene `.js` files into GPU-ready bundles (supports `--sync`)
- `scripts/sync_bundles.py` — scans `lbm_js/` and builds missing bundles in `bundles/`
- `scripts/measure.sh` — samples CPU%, RSS, and frame-count delta for a running `lbm_wall` PID
- `lbm_engine.py`, `lbm_preview.py`, `libs/`, `poc/` — earlier Python prototype engine, pygame preview window, and IFF LBM (PBM/ILBM) exporters kept for reference and testing

## Testing & Performance Measurement

Run the Rust workspace test suite:

```bash
cargo test --workspace
```

Run the Python scene-bundle tests:

```bash
python3 -m unittest tests.test_bundle
```

Measure idle CPU, memory, and frame delta over 60 seconds:

```bash
scripts/measure.sh "$(pidof lbm_wall)" 60
```

## License

Code in this repository is licensed under the [MIT License](LICENSE). This license applies only to the software here and does not cover Mark J. Ferrari's copyrighted *Living Worlds* artwork or scene files.
