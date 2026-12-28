"""The client overlay holds exactly the pinned creator files at the paths the client opens, or nothing."""

from __future__ import annotations

import shutil
import sys
import tempfile
import unittest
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
            sorted(path for _, path, _ in client_overlay.OVERLAY),
        )
        client_overlay.install(self.client)  # the harness's call
        for name, path, _ in client_overlay.OVERLAY:
            bundle_common.safe_manifest_path(path)  # the launcher accepts it
            data = (client_overlay.CACHE / name).read_bytes()
            self.assertEqual((self.out / path).read_bytes(), data, path)
            self.assertEqual((self.client / path).read_bytes(), data, path)
            if path.startswith("Resources/"):  # replaces a table the shipped client opens
                self.assertTrue((bundle_common.CLIENT_RESOURCES.parent / path).is_file(), path)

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
