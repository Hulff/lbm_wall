# Requirements

## v1

### Validation
- [x] **VAL-01**: Preview matches web demo on a real scene (Phase 0)

### Bundle
- [ ] **BND-01**: `scene2bundle.py` outputs `indices.bin`, `scene.json`, `palettes.bin`, `hist.json`
- [ ] **BND-02**: Preview engine loads bundle and renders identically to `.js`

### Core
- [ ] **COR-01**: Time to palette pair plus blend factor
- [ ] **COR-02**: Cycle stepping and weather grade parameters
- [ ] **COR-03**: Weather crossfade; weather source behind a trait
- [ ] **COR-04**: Unit tests for blend math and weather mapping

### Weather and theme
- [ ] **WTH-01**: Open-Meteo polling every 15–30 min, cache, "clear" fallback, plain config file
- [ ] **THM-01**: Dominant colors from histogram in OKLab
- [ ] **THM-02**: Hysteresis export (threshold, bucket change, ~10 min minimum)
- [ ] **THM-03**: Outputs `current.png`, `palette.json`, optional `on_change_hook`

### Renderer
- [ ] **RND-01**: wgpu layer-shell background surface, R8 index texture, palette texture
- [ ] **RND-02**: Frame callbacks; sleep until next step; pause when covered
- [ ] **RND-03**: Control socket: `set-scene`, `pause`, `resume`, `status`, `quit`
- [ ] **RND-04**: Launchable via Hyprland `exec-once`

### Polish
- [ ] **PLS-01**: Battery-aware cycle rate
- [ ] **PLS-02**: Multi-monitor
- [ ] **PLS-03**: Optional rain overlay
- [ ] **PLS-04**: README with copyright note; tests; cleaned config

### Ukishima
- [ ] **UKI-01**: Research repo (wallpaper service, weather cache, palette JSON, IPC)
- [ ] **UKI-02**: Live wallpaper picker entry, start/stop renderer, replace awww per monitor, restore on startup

## Out of Scope
- Windows port, art redistribution

## Traceability
| Req | Phase |
|-----|-------|
| VAL-01 | 0 |
| BND-01, BND-02 | 1 |
| COR-01..04 | 2 |
| WTH-01, THM-01..03 | 3 |
| RND-01..04 | 4 |
| PLS-01..04 | 5 |
| UKI-01..02 | 6 |
