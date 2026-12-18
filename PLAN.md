# lbm_wall: Project Plan

A lightweight, GPU-rendered live wallpaper for Linux/Wayland (Hyprland) built from Living Worlds scenes (Mark Ferrari's color-cycling pixel art), with palettes that follow the time of day and the weather.

> **Art not included.** The scenes are copyrighted by Mark J. Ferrari. The tools only process files you already have, for personal use. Do not redistribute converted images.

## 1. Goals

- Render on the GPU, fast and lightweight: near-zero CPU, and about zero GPU when a window covers the wallpaper.
- Change the look by time of day (from the PC clock) and by weather (clear, cloudy, rain).
- Hand colors to wallpaper-driven theming tools (wallust, matugen, HyDE wallbash) through a palette or a PNG, only on big changes. Small palette shifts do not trigger a recolor.
- Rust, with a clean split so a Windows port is possible later.
- Integrate with the Ukishima shell and Hyprland instead of building a new launcher. This is the last phase.

## 2. Key facts about the scenes

Each scene is a `.js` file containing `CanvasCycle.initScene({...})` with:

- `base`: one 640x480 image of palette indices, plus a default palette and cycle ranges.
- `palettes`: named alternates, each a full 256-color palette plus cycle ranges.
- `timeline`: `{seconds_since_midnight: palette_name}`.

Time of day is just a different palette over the same pixels. This makes GPU rendering cheap: the index image is uploaded once, and everything else is a 1 KB palette.

## 3. Architecture

```
scene .js --(scene2bundle.py)--> bundle (indices, palettes, timeline, histogram)

lbm_core (Rust library): time, weather, blend, grade, cycle stepping, color extraction
        |
lbm_wall (Rust binary): layer-shell surface + wgpu render loop + control socket
        ^
        |  later: Ukishima starts, stops and configures it
```

### 3.1 Scene bundle format

- `indices.bin`: 640x480 raw palette indices, uploaded straight into an `R8` texture.
- `scene.json`: raw palettes, cycle ranges, rates and flags, timeline, and weather grade presets.
- `palettes.bin`: all palettes as N x 256 x RGB, ready to upload as 256x1 textures.
- `hist.json`: precomputed index histogram, for cheap dominant-color extraction.

The bundle replaces the LBM/ILBM pipeline as the main format. `worlds2lbm.py` stays as a side export for swaybg-lbm compatibility.

The cycle data must survive conversion exactly. Store the raw values from the `.js` and keep their interpretation (rate/280, reverse flag) in code, so the constants can be fixed later without reconverting.

### 3.2 GPU rendering

- Index image as an `R8` texture with NEAREST sampling. Indices are never interpolated.
- Palette as a 256x1 RGBA texture. Color cycling only re-uploads this 1 KB.
- Palette blending (time of day, weather) is a `mix()` in the fragment shader.
- Weather is a shader grade on top of the time palette, since the scenes have no weather palettes: cloudy lowers saturation and brightness with a cooler tint; rain is a stronger version, with an optional cheap procedural rain overlay.
- For smooth upscaling on large monitors, do the palette lookup on neighboring texels and blend the resulting colors, not the indices.

### 3.3 Staying lightweight

- Render only when something changed. Compute the time of the next cycle step or palette change and sleep until then.
- Use Wayland frame callbacks. When a window fully covers the wallpaper, the compositor stops sending them and usage drops to about zero.
- Lower the cycle rate or pause on battery.
- Python is fine for prototypes and tooling, not for the render loop.

### 3.4 Time and weather

- Time: the system clock picks the timeline palette pair and the blend factor between them.
- Weather: poll a keyless source such as Open-Meteo every 15 to 30 minutes (lat/lon from config) and map WMO weather codes to clear, cloudy or rain.
- Crossfade weather changes over a few minutes so nothing pops.
- Cache the last result so an offline boot works, and fall back to "clear".
- The weather source sits behind a trait, so it can be swapped later (for example, Ukishima's cache).

### 3.5 Handing colors to theming tools

- Extract from a stable frame: the palette without cycle offset, so cycling causes no jitter.
- Weight each of the 256 palette entries by the precomputed histogram and run median-cut or k-means in OKLab. This takes microseconds.
- Hysteresis for "big change only": store the last exported dominant colors (6 to 8), and re-export only when the mean color distance passes a threshold, or when the time bucket or weather state changes, with a minimum interval (about 10 minutes) so it cannot flap.
- Outputs: `~/.cache/lbm_wall/current.png`, `~/.cache/lbm_wall/palette.json`, and an optional `on_change_hook` command from the config (for example, `wallust run current.png`). The exact HyDE wallbash command still needs to be checked.

### 3.6 Control socket

A small Unix socket on the renderer with `set-scene`, `pause`, `resume`, `status` and `quit`. This is what Ukishima will use later, so the integration needs no renderer changes.

## 4. Language choice: Rust

- Performance is about equal to C for this workload. The cost is dominated by the GPU and the compositor, so the design matters more than the language.
- Footprint: `wgpu` is heavier than raw EGL + GLES2 (bigger binary and more RAM at startup) but fine for a wallpaper. If RAM matters, a thinner binding (`glow` plus `glutin` or `khronos-egl`) lands close to C, and the core stays unchanged.
- Windows port: `wgpu` already targets DX12 and Vulkan, so the shader and render code are shared. Only the wallpaper surface is platform-specific.
- Keep platform code in a thin layer: Wayland `wlr-layer-shell` on Linux, and on Windows a window parented behind the desktop icons (the WorkerW approach, fiddly across Windows versions).
- The theming export is Linux-specific. On Windows, the system derives its accent color from the wallpaper itself.

These are judgments from experience with these stacks, not benchmarks. A 50-line test of each would settle the RAM question if it matters.

## 5. Phases

### Phase 0: Validate on a real scene

- Run `render_at.py` and `lbm_preview.py` on an actual scene file. So far everything was tested only on synthetic scenes.
- Check the two unverified assumptions against the web demo: cycle speed (rate/280 steps per second) and the CRNG flag value 2 meaning reverse direction.
- **Done when:** the preview looks right next to the web demo.

### Phase 1: Scene bundle converter

- Write `scene2bundle.py` on top of what `lbm_engine.py` already parses.
- Output `indices.bin`, `scene.json`, `palettes.bin` and `hist.json`. Keep the LBM export as a side output.
- **Done when:** the preview engine loads the bundle and renders identically to the `.js`.

### Phase 2: `lbm_core` in Rust (headless)

- Time to palette pair plus blend factor, cycle stepping, weather grade parameters, and crossfade logic.
- Weather input behind a trait.
- Unit tests for the blend math and the weather mapping.
- **Done when:** a simulated day prints the palette pair, blend and grade over time, and the tests pass.

### Phase 3: Standalone weather and theme export

- Open-Meteo polling with a cache and a "clear" fallback, configured from a plain config file.
- Dominant-color extraction from the histogram, hysteresis, and `current.png`, `palette.json` and the optional hook.
- **Done when:** a simulated day produces only a handful of exports instead of a stream.

### Phase 4: Renderer

- `wgpu` plus a layer-shell background surface, frame callbacks, sleeping until the next step, pausing when covered.
- The control socket from section 3.6.
- Launchable from `hyprland.conf` with `exec-once`, so it works on any Hyprland setup without Ukishima.
- **Done when:** the wallpaper shows with near-zero CPU, and about zero when covered by a fullscreen window.

### Phase 5: Polish

- Battery-aware cycle rate, multi-monitor support, the optional rain overlay.
- README with setup, usage and the copyright note.
- Tests and a cleaned-up config.

### Phase 6: Ukishima integration (last)

Ukishima is a Quickshell (QML) shell for Hyprland, controlled through Quickshell IPC calls. This phase begins with research, since the repo has not been read yet.

1. **Research the repo.** The wallpaper service that calls awww, the weather cache format, how the palette JSON is generated, and its IPC and state-file conventions.
2. **Decide what to reuse.** Possibly read its weather cache instead of polling, and hand it `current.png` or the palette in the form its pipeline expects.
3. **Build the integration.** A "live wallpaper" entry in the wallpaper picker, starting and stopping the renderer, and stepping awww aside on that monitor, since awww only shows images and cannot run a live shader. Also restore on startup and handle multi-monitor.

## 6. Open decisions and risks

- **Repo identity:** the search found `amanhex/Ukishima`, while the link given was `Hulff/Ukishima`. Confirm whether they are the same project or a fork before relying on its structure.
- **awww conflict:** only one client can own the background layer on a monitor, so animated mode must replace awww there.
- **Unverified assumptions:** the cycle speed constant and the reverse flag (Phase 0).
- **Theming hook for HyDE:** the exact wallbash regeneration command is unconfirmed.
- **Footprint:** `wgpu` versus a thinner GL binding, decided only if RAM turns out to matter.
- **Windows surface:** the WorkerW approach needs its own research when that port starts.

## 7. Next step

Start Phase 0 with a real scene `.js` file, or begin Phase 1 against the documented format if no scene is available yet.