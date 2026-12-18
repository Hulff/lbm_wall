# lbm_wall

## What This Is

Lightweight GPU-rendered live wallpaper for Linux/Wayland (Hyprland), built from Living Worlds scenes (Mark Ferrari's color-cycling pixel art). Palettes follow time of day and weather. Full design: [PLAN.md](../PLAN.md).

> Art not included. Scenes are copyrighted by Mark J. Ferrari. Tools process files the user already has, for personal use. No redistribution of converted images.

## Core Value

Near-zero CPU, and about zero GPU when covered, while the wallpaper stays animated and tracks time and weather.

## Requirements

### Validated

- ✓ Phase 0: preview engine (`render_at.py`, `lbm_preview.py`) renders a real scene and matches the web demo (cycle speed and reverse flag confirmed) — Phase 0

### Active

- [ ] Scene bundle converter (`scene2bundle.py`)
- [ ] `lbm_core` Rust library (time, weather, blend, cycle, grade)
- [ ] Weather polling (Open-Meteo) with cache and "clear" fallback
- [ ] Dominant-color extraction and theme export with hysteresis
- [ ] wgpu layer-shell renderer with control socket
- [ ] Polish: battery-aware rate, multi-monitor, rain overlay, README
- [ ] Ukishima integration (last)

### Out of Scope

- Bundling or distributing Ferrari's art — copyright
- Windows port now — only keep platform code thin
- New launcher — integrate with Ukishima and Hyprland instead

## Context

- Scenes: `.js` with `CanvasCycle.initScene`: 640x480 index image, palettes, cycle ranges, timeline.
- Time of day = different palette over the same pixels. Index image uploaded once; palette is 1 KB.
- Existing: `lbm_engine.py`, `lbm_preview.py`, `worlds2lbm.py`.

## Constraints

- Rust for core and renderer; Python only for tooling.
- Render only on change; honor Wayland frame callbacks.
- Cycle data stored raw; interpretation kept in code.

## Key Decisions

| Decision | Rationale | Outcome |
|----------|-----------|---------|
| Rust + wgpu | Shared shader, Windows path | — Pending |
| Bundle format replaces LBM | Direct GPU upload | — Pending |
| Weather as shader grade | Scenes have no weather palettes | — Pending |
| Ukishima last | Needs repo research | — Pending |

## Evolution

Updated at phase transitions and milestone boundaries.

---
*Last updated: 2026-12-18 after initialization (Phase 0 complete)*
