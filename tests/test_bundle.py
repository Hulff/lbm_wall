import itertools, json, pathlib, sys, tempfile, unittest

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from lbm_engine import Engine, load  # noqa: E402
from scene2bundle import convert  # noqa: E402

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


if __name__ == "__main__":
    unittest.main()
