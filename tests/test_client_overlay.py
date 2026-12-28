"""The private launcher and the disposable harness must install the same client overlay."""

from __future__ import annotations

import shutil
import struct
import sys
import tempfile
import unittest
import zlib
from datetime import datetime, timezone
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts" / "bundle"))

import bundle_common  # noqa: E402
import client_overlay  # noqa: E402

SKIN_TONE = "public-CharacterCreateCustomizationSkinTone.txt"


class ClientOverlayTest(unittest.TestCase):
    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="osfr-client-overlay-"))
        self.out = self.temp / "overlay"
        self.client = self.temp / "client"

    def tearDown(self):
        shutil.rmtree(self.temp)

    def test_snow_days_crosses_january_and_preserves_other_terrain_rows(self):
        calendar = self.client / "custom/TerrainCalendarDefinitions.txt"
        calendar.parent.mkdir(parents=True)
        other = b"2^Valentines^2014-02-04T00:00:00Z^2014-03-11T23:59:59Z^1^0\r\n"
        calendar.write_bytes(b"1^Christmas^2013-11-22T00:00:00Z^2014-01-13T23:59:59Z^1^0\r\n" + other)
        content = ROOT / "prototype/osfr-tools/data/content"
        for y, m, d, start in [(2026, 12, 1, 2026), (2027, 1, 14, 2026), (2027, 1, 15, 2027)]:
            client_overlay.stage_terrain_calendar(self.client, content, datetime(y, m, d, tzinfo=timezone.utc))
            row = f"1^Christmas^{start}-12-01T00:00:00Z^{start + 1}-01-15T00:00:00Z^0^0\r\n"
            self.assertEqual(calendar.read_bytes(), row.encode() + other)
    def test_overlay_is_what_the_harness_installs(self):
        manifest = client_overlay.build(self.out)
        bundle_common.verify_manifest(self.out)
        self.assertEqual(
            [entry["path"] for entry in manifest["files"]],
            sorted([path for _, path, _ in client_overlay.OVERLAY] + [client_overlay.START_CARD, *client_overlay.GATE_TERRAIN]),
        )
        client_overlay.install(self.client)  # the harness's call
        movie = (self.out / client_overlay.START_CARD).read_bytes()
        self.assertEqual((self.client / client_overlay.START_CARD).read_bytes(), movie)
        body = zlib.decompress(movie[8:])
        self.assertEqual(struct.unpack_from("<I", movie, 4)[0], len(body) + 8)
        # The icon clip must be addressable by setIcon and end just before
        # ShowFrame + End, without consuming the next top-level tag.
        sprite_end = 8966 + struct.unpack_from("<I", body, 8962)[0]
        clip_end = 9116 + struct.unpack_from("<I", body, 9112)[0]
        self.assertEqual(body[clip_end - 5:clip_end], b"icon\0")
        self.assertEqual(body[clip_end:sprite_end], b"\x40\0\0\0")
        for name, path, _ in client_overlay.OVERLAY:
            bundle_common.safe_manifest_path(path)  # the launcher accepts it
            data = (client_overlay.CACHE / name).read_bytes()
            self.assertEqual((self.out / path).read_bytes(), data, path)
            self.assertEqual((self.client / path).read_bytes(), data, path)
            if path.startswith("Resources/"):  # replaces a table the shipped client opens
                self.assertTrue((bundle_common.CLIENT_RESOURCES.parent / path).is_file(), path)

    def test_gate_tiles_select_a_real_map_without_moving_or_changing_collision(self):
        client_overlay.install_generated(self.client)
        for path, gate, page in (
            ("custom/FabledRealms_20_-12.gcnk", (23, -11, 1825), 2),
            ("custom/FabledRealms_20_-8.gcnk", (21, -7, 18597), 3),
        ):
            pack, offset, _, size, *rest = client_overlay.GATE_TERRAIN[path]
            with (bundle_common.CLIENT_RESOURCES.parent / pack).open("rb") as source:
                source.seek(offset)
                original = source.read(size)
            fixed = (self.client / path).read_bytes()
            self.assertEqual(original[:12], fixed[:12])
            def collision(blob):
                return blob[16 + struct.unpack_from("<I", blob, 12)[0]:]
            self.assertEqual(collision(original), collision(fixed))
            body = zlib.decompress(fixed[16:])
            self.assertIn(struct.pack("<4ifi", *gate, page, -1000.0, 1), body)
            expected = bytearray(zlib.decompress(original[16:]))
            for tile in rest[-1]:
                at = expected.index(struct.pack("<4ifi", *tile, 0, -1000.0, 1))
                expected[at + 12] = page
            self.assertEqual(body, expected)

    def test_existing_terrain_edit_refuses_the_whole_patch(self):
        target = self.client / "custom/FabledRealms_20_-8.gcnk"
        target.parent.mkdir(parents=True)
        target.write_bytes(b"local changes")
        with self.assertRaisesRegex(ValueError, "refusing to replace"):
            client_overlay.install(self.client)
        self.assertEqual(target.read_bytes(), b"local changes")
        self.assertEqual(list(target.parent.iterdir()), [target])

    def test_launch_from_an_already_patched_client_preserves_local_changes(self):
        client_overlay.install_generated(self.client)
        client_overlay.install_generated(self.client)
        target = self.client / client_overlay.START_CARD
        target.write_bytes(b"another build")
        with self.assertRaisesRegex(ValueError, "refusing to replace"):
            client_overlay.install_generated(self.client)
        self.assertEqual(target.read_bytes(), b"another build")

    def test_unknown_client_movie_does_not_install_a_partial_overlay(self):
        self.client.mkdir()
        pack = self.client / "Assets_008.pack"
        pack.write_bytes(b"unsupported version")
        with self.assertRaisesRegex(ValueError, "MinigameStartScreen"):
            client_overlay.install(self.client)
        self.assertEqual(list(self.client.iterdir()), [pack])

    def test_tampered_table_is_refused_and_nothing_written(self):
        cache = self.temp / "cache"
        cache.mkdir()
        for name, _, _ in client_overlay.OVERLAY:
            shutil.copyfile(client_overlay.CACHE / name, cache / name)
        table = cache / SKIN_TONE
        table.write_bytes(table.read_bytes() + b"1000001^6562^551^272^Pixie^Female^429660^Ivory^\r\n")
        with self.assertRaisesRegex(ValueError, "SkinTone"):
            client_overlay.build(self.out, cache)
        self.assertFalse(self.out.exists())
        self.client.mkdir()
        with self.assertRaisesRegex(ValueError, "SkinTone"):
            client_overlay.install(self.client, cache)
        self.assertEqual(list(self.client.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
