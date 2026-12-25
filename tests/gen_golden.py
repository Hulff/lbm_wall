#!/usr/bin/env python3
"""Dump Engine palettes for the Rust golden test.

usage: python3 tests/gen_golden.py [bundles/may]
Writes crates/lbm_core/tests/golden.json
"""
import json, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from lbm_engine import Engine, load  # noqa: E402

bundle = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "bundles" / "may")
scene = load(bundle)
window = 600
eng = Engine(scene, window)

secs_list = {0, 10000, 19560, 43200, 45300, 59400, 66600, 86399}
for s, _ in scene.timeline[:: max(1, len(scene.timeline) // 6)]:
    secs_list |= {s - 300, s - 1, s, s + 1}
secs_list = sorted(x % 86400 for x in secs_list)

cases = []
for secs in secs_list:
    for t in (0.0, 1.7, 55.3, 1234.5):
        pal, _ = eng.palette(secs, t)
        cases.append({"secs": secs, "t": t, "palette": pal.astype(int).ravel().tolist()})

out = ROOT / "crates" / "lbm_core" / "tests" / "golden.json"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps({"window": window, "cases": cases}))
print(out, len(cases), "cases")
