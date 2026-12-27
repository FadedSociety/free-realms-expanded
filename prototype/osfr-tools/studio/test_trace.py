import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trace


class Trace(unittest.TestCase):
    config = dict(radius=80, rotation=-90, z_axis='down', pixels_per_meter=2, step=6)

    def test_measured_path_projects_neighbouring_markers_not_player_or_corners(self):
        image = np.zeros((160, 160, 3), np.uint8)
        y, x = np.ogrid[:160, :160]
        for u, v in [(100, 60), (108, 60), (80, 80), (10, 10)]:
            image[abs(x-u) + abs(y-v) <= 4] = [235, 10, 10]
        points = trace.positions([[6, 123, 234, .91]], True)
        sample, = trace.samples([(0, image), (6, image)], self.config, points, True, 0)
        self.assertEqual(sample['confidence'], .91)
        self.assertCountEqual(sample['dots'], [[133, 244], [133, 248]])

    def test_scroll_is_opposite_player_motion_and_cut_needs_new_anchor(self):
        terrain = np.random.default_rng(1).integers(0, 100, (160, 160, 3), dtype=np.uint8)
        blank = np.zeros_like(terrain)
        frames = [(0, terrain), (6, np.roll(terrain, (4, -8), axis=(0, 1))),
                  (12, blank), (18, terrain), (21, terrain)]
        points = trace.positions([[0, 10, 30], [21, 45, 70]], False)
        config = dict(self.config, rotation=0, z_axis='up')
        moved, lost, resumed, anchored = trace.samples(frames, config, points, False, 6)
        self.assertAlmostEqual(moved['x'], 14, delta=.05)
        self.assertAlmostEqual(moved['z'], 32, delta=.05)
        self.assertEqual((lost['confidence'], resumed['confidence']), (0, 0))
        self.assertEqual((anchored['frame'], anchored['x'], anchored['z']), (21, 45, 70))

    def test_mosaic_recovers_after_cut_and_refuses_duplicate_rooms(self):
        terrain = np.random.default_rng(7).integers(0, 180, (360, 660, 3), dtype=np.uint8)
        terrain[20:180, 450:610] = terrain[20:180, 20:180]
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'zone.json'
            Image.fromarray(terrain).save(path.with_suffix('.png'))
            path.write_text(json.dumps(dict(image='zone.png', width_px=660, height_px=360,
                axes=dict(row='-x', col='+z'), origin_world=dict(x=500, z=-75), units_per_px=.5)))
            locate = trace.mosaic_matcher(path, dict(self.config, bounds=[325, -70, 495, 245]))
        frames = [(0, terrain[50:210, 220:380]), (6, np.zeros((160, 160, 3), np.uint8)),
                  (12, terrain[20:180, 20:180]), (18, terrain[190:350, 480:640])]
        first, blank, duplicate, last = trace.samples(frames, self.config, {}, False, 0, locate)
        self.assertEqual((first['x'], first['z']), (434.75, 75.25))
        self.assertEqual((blank['confidence'], duplicate['confidence']), (0, 0))
        self.assertEqual(duplicate['dots'], [])
        self.assertEqual((last['x'], last['z']), (364.75, 205.25))

    def test_dense_enemy_diamonds_do_not_hide_or_disambiguate_a_room(self):
        rng = np.random.default_rng(31)
        terrain = rng.integers(44, 76, (180, 560, 1), dtype=np.uint8).repeat(3, axis=2)
        terrain[10:170, 390:550] = terrain[10:170, 10:170]
        with TemporaryDirectory() as folder:
            path = Path(folder) / 'zone.json'
            Image.fromarray(terrain).save(path.with_suffix('.png'))
            path.write_text(json.dumps(dict(image='zone.png', width_px=560, height_px=180,
                axes=dict(row='-x', col='+z'), origin_world=dict(x=500, z=-75), units_per_px=.5)))
            locate = trace.mosaic_matcher(path, self.config)
        y, x = np.ogrid[:160, :160]
        markers = abs(x % 22 - 11) + abs(y % 22 - 11) <= 6
        for left in (10, 200):
            frame = terrain[10:170, left:left+160].copy()
            frame[markers] = [220, 3, 5]
            frame[22:33, 48:71] = [252, 208, 11]
            px, pz, confidence = locate(frame)
            if left == 10:
                self.assertEqual(confidence, 0, 'identical room behind different HUD markers')
            else:
                self.assertEqual((px, pz), (454.75, 65.25))
                self.assertGreater(confidence, .95)

    def test_rejects_ambiguous_frames_and_invalid_imports(self):
        for rows in ([[6, 1, 2, .9], [6, 2, 3, .7]], [[-1, 1, 2, .8]],
                     [[0, float('nan'), 2, .8]], [[0, 1, 2, 1.1]]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                trace.positions(rows, True)


if __name__ == '__main__':
    unittest.main()
