import itertools, json, pathlib, sys, tempfile, unittest

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from lbm_engine import Engine, load, scene_from_dict  # noqa: E402
from scene2bundle import BUNDLE_FILES, convert, sync_dir  # noqa: E402

SCENES = sorted(
    p
    for p in (ROOT / "lbm_js").glob("*.js")
    if p.read_text(errors="ignore").lstrip().startswith("CanvasCycle.initScene")
)  # skips stray non-scene files (e.g. a saved 404 page)


class BundleRoundTrip(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # json5 parsing is slow: parse each .js once.
        cls.tmp = tempfile.TemporaryDirectory()
        cls.cases = []
        for js in SCENES:
            scene = load(js)
            out = pathlib.Path(cls.tmp.name) / js.stem
            convert(scene, out)
            cls.cases.append((js.name, scene, out))

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_scenes_present(self):
        self.assertTrue(SCENES)

    def test_render_identical(self):
        for name, a, out in self.cases:
            with self.subTest(scene=name):
                b = load(out)
                self.assertEqual((a.w, a.h), (b.w, b.h))
                self.assertEqual(a.timeline, b.timeline)
                for blend in (0, 600):
                    ea, eb = Engine(a, blend), Engine(b, blend)
                    for secs, t in itertools.product(
                        (0, 6 * 3600, 12 * 3600, 18 * 3600, 23 * 3600), (0, 1.7, 55.3)
                    ):
                        self.assertTrue(
                            np.array_equal(ea.render(secs, t), eb.render(secs, t)),
                            (blend, secs, t),
                        )

    def test_histogram(self):
        for name, s, out in self.cases:
            with self.subTest(scene=name):
                hist = json.loads((out / "hist.json").read_text())
                self.assertEqual(sum(hist), s.w * s.h)
                self.assertEqual(hist, np.bincount(s.px.ravel(), minlength=256).tolist())


class SyncDirTests(unittest.TestCase):
    SYNTH_JS = (
        "CanvasCycle.initScene({\n"
        "  base: { filename: 'T.LBM', width: 2, height: 2,\n"
        "    colors: [[10, 20, 30]], cycles: [], pixels: [0, 0, 0, 0] },\n"
        "  palettes: { p0: { colors: [[10, 20, 30]], cycles: [] } },\n"
        "  timeline: { '0': 'p0' }\n"
        "});\n"
    )

    def test_sync_creates_skips_and_forces(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            src = root / "src"
            out = root / "out"
            src.mkdir()
            (src / "valid.js").write_text(self.SYNTH_JS)
            (src / "broken.js").write_text("<html>404 Not Found</html>")

            res1 = sync_dir(src, out)
            self.assertEqual(res1["created"], [out / "valid"])
            self.assertEqual(res1["skipped_existing"], [])
            self.assertEqual(res1["skipped_invalid"], [src / "broken.js"])
            self.assertEqual(res1["failed"], [])
            for fname in BUNDLE_FILES:
                self.assertTrue((out / "valid" / fname).is_file())

            mtime_before = (out / "valid" / "scene.json").stat().st_mtime_ns
            res2 = sync_dir(src, out)
            self.assertEqual(res2["created"], [])
            self.assertEqual(res2["skipped_existing"], [out / "valid"])
            self.assertEqual(res2["skipped_invalid"], [src / "broken.js"])
            self.assertEqual(res2["failed"], [])
            self.assertEqual(
                (out / "valid" / "scene.json").stat().st_mtime_ns, mtime_before
            )

            res3 = sync_dir(src, out, force=True)
            self.assertEqual(res3["created"], [out / "valid"])
            self.assertEqual(res3["skipped_existing"], [])
            self.assertEqual(res3["failed"], [])

    def test_normalizes_mac_clut_index_0_and_255(self):
        base_colors = [[i, i, i] for i in range(256)]
        tl_colors = [[255 - i if i in (0, 255) else (i + 1) % 256, 10, 20] for i in range(256)]
        tl_colors[0] = [255, 255, 255]
        tl_colors[255] = [0, 0, 0]
        scene = scene_from_dict(
            {
                "base": {
                    "width": 2,
                    "height": 2,
                    "colors": base_colors,
                    "cycles": [],
                    "pixels": [0, 1, 2, 255],
                },
                "palettes": {"p0": {"colors": tl_colors, "cycles": []}},
                "timeline": {"0": "p0"},
            },
            "clut_test",
        )
        self.assertEqual(scene.palettes["p0"].colors[0].tolist(), [0, 0, 0])
        self.assertEqual(scene.palettes["p0"].colors[255].tolist(), [255, 255, 255])
        self.assertEqual(scene.palettes["p0"].colors[1].tolist(), [2, 10, 20])


class ContinuousBlendTests(unittest.TestCase):
    def _make_scene(self, timeline, palettes_map):
        import numpy as np
        from lbm_engine import Pal, Scene

        px = np.zeros((1, 1), dtype=np.uint8)
        base = Pal([[0, 0, 0]] * 256, [])
        pals = {k: Pal([[v[0], v[1], v[2]]] + [[0, 0, 0]] * 255, []) for k, v in palettes_map.items()}
        return Scene("blend_test", px, base, pals, timeline)

    def test_may_0526_sky_and_holds(self):
        bundle = ROOT / "bundles" / "may"
        if not bundle.exists():
            self.skipTest("bundles/may missing")
        scene = load(bundle)
        eng = Engine(scene, 600)

        # 05:26 (19560s): 42.37% between vw5r (15,19,55) and vw5b (119,151,203) -> (59,75,118)
        col, _, lbl = eng.palette_at(19560)
        self.assertEqual(col[1].tolist(), [59, 75, 118])
        self.assertTrue(lbl.startswith("vw5r>vw5b"))

        # Hold intervals: 01:30->05:01 and 11:00->12:00
        col_hold1, _, lbl_hold1 = eng.palette_at(10000)
        self.assertEqual(lbl_hold1, "vw5r")
        self.assertEqual(col_hold1.tolist(), scene.palettes["vw5r"].colors.tolist())

        col_hold2, _, lbl_hold2 = eng.palette_at(41400)
        self.assertEqual(lbl_hold2, "vw5k")
        self.assertEqual(col_hold2.tolist(), scene.palettes["vw5k"].colors.tolist())

        # Long intervals midpoints: 12:35, 16:30, 18:30
        for secs, expected_lbl in [(45300, "vw5k>vw5k-l 50%"), (59400, "vw5l>vw5m 50%"), (66600, "vw5n>vw5o 50%")]:
            _, _, lbl_mid = eng.palette_at(secs)
            self.assertEqual(lbl_mid, expected_lbl)

    def test_edges_zero_span_and_midnight_wrap(self):
        scene = self._make_scene(
            {300: "a", 72000: "b"},
            {"a": (0, 0, 100), "b": (200, 0, 0)},
        )
        eng = Engine(scene, 600)
        # Exact s0
        col0, _, lbl0 = eng.palette_at(300)
        self.assertEqual(col0[0].tolist(), [0, 0, 100])
        self.assertEqual(lbl0, "a")
        # Exact s1 (next entry)
        col1, _, lbl1 = eng.palette_at(72000)
        self.assertEqual(col1[0].tolist(), [200, 0, 0])
        self.assertEqual(lbl1, "b")
        # Midnight wrap at 00:00 (14400 / 14700 from b -> a)
        col_mid, _, _ = eng.palette_at(0)
        expected = round(200 * (300 / 14700))
        self.assertEqual(int(col_mid[0][0]), expected)

        # Zero span (s1 == s0) must not divide by zero
        s_zero = self._make_scene({3600: "a"}, {"a": (10, 20, 30)})
        col_z, _, _ = Engine(s_zero, 600).palette_at(3600)
        self.assertEqual(col_z[0].tolist(), [10, 20, 30])


if __name__ == "__main__":
    unittest.main()
