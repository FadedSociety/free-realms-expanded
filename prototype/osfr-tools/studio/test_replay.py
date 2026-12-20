import math
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import replay


class Replay(unittest.TestCase):
    def setUp(self):
        self.route = replay.load(Path(__file__).parent / 'routes/cracked-claw.json')
        self.content = replay.ROOT / 'data/content'

    def test_short_turn_across_north_and_reversed_time(self):
        self.assertAlmostEqual(replay.turn_ms(math.pi - .1, -math.pi + .1), 145, delta=1)
        self.route['steps'][1]['t'] = 0
        with self.assertRaisesRegex(ValueError, 'increasing'):
            replay.compile_route(self.route, self.content)

    def test_reference_frames_and_remote_interaction(self):
        plan = replay.compile_route(self.route, self.content)
        marker = next(p for p in plan['legs'] if p.get('use') == 'bones_3')
        self.assertEqual(marker['frame'], 2443)
        self.route['steps'][0]['use'] = 'bones_3'
        with self.assertRaisesRegex(ValueError, 'outside'):
            replay.compile_route(self.route, self.content)

    def test_reference_zoom_rejects_out_of_movie_range_and_allows_unmeasured_routes(self):
        for zoom in (74, 301, '175', True):
            with self.subTest(zoom=zoom), self.assertRaisesRegex(ValueError, 'minimap'):
                replay.compile_route(dict(self.route, minimap_zoom=zoom), self.content)
        del self.route['minimap_zoom']
        self.assertIsNone(replay.compile_route(self.route, self.content)['minimap_zoom'])

    def test_second_slot_does_not_overlap_the_basic_recast(self):
        self.assertEqual(replay.combat_inputs({'attack': 2200, 'super_ms': 1850}),
                         [[0, '1'], [700, '1'], [1850, '2']])
        self.assertEqual(replay.combat_inputs({'attack': 850, 'super_ms': 0}), [[0, '2'], [700, '1']])

    def test_return_swing_tracks_the_live_miner_not_the_pile_or_a_dead_body(self):
        active = {'run_save': {'lives': [4, 1], 'fight': 12}, 'enemies': [
            {'guid': 0x4647000000000C02, 'position': [11, 30, 8]}]}
        self.assertEqual(replay.target_position(active, 1), [11, 30, 8])
        active['run_save']['lives'][1] = 2
        self.assertIsNone(replay.target_position(active, 1))

    def test_count_uses_live_floor_not_authored_spot_or_enemy_array_index(self):
        scene = {'id': 12, 'actors': {'a': {'definition': 'prop'}, 'b': {'definition': 'toad'},
                                       'c': {'definition': 'cray'}, 'd': {'definition': 'cray'}}}
        base = 0x4647000000000000 | (12 << 8)
        active = {'run_save': {'lives': [1, 1, 1, 0]}, 'enemies': [
            {'guid': base + 3, 'position': [5, 30, 8]}, {'guid': base + 2, 'position': [5, 41, 8]},
            {'guid': base + 4, 'position': [5, 41, 8]}]}
        counts, placed = replay.inspect_pack(scene, active, [0, 39, 0, 10, 43, 10])
        self.assertEqual(counts, {'toad': 1})
        self.assertEqual(placed, [['b', 5, 41, 8]])


if __name__ == '__main__':
    unittest.main()
