"""Build ground-height grids for every zone the content names.

Reads the zone (chunk name, zone id) pairs from encounters.json (world and
dungeons), field_battles.json, ship_combat.json and fights/*.json, then runs osfr-terrain for
each. Output: lab/terrain/zone_<id>.hgt, derived from client data, so it stays
out of Git. The launcher passes --terrain lab/terrain when it exists.

    python -I project/scripts/build_terrain.py [--content DIR ...]
    python -I project/scripts/build_terrain.py --zone 1238
    python -I project/scripts/build_terrain.py --zone 1218 --catalog CLIENT_TSV --obstacles --out QA_DIR
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LAB = ROOT / "lab"
TOOLS = Path(__file__).resolve().parents[1] / "prototype/osfr-tools"


def zones_from(content_dirs):
    zones = {}
    rails = set()
    for directory in content_dirs:
        encounters = directory / "encounters.json"
        if encounters.is_file():
            data = json.loads(encounters.read_text(encoding="utf-8"))
            for zone in [data.get("world")] + [d.get("zone") for d in data.get("dungeons", [])]:
                if zone and zone.get("name"):
                    zones[zone["zone_id"]] = zone["name"]
        battles = directory / "field_battles.json"
        if battles.is_file():
            for battle in json.loads(battles.read_text(encoding="utf-8")).get("battles", []):
                zone = battle.get("zone") or {}
                if zone.get("name"):
                    zones[zone["zone_id"]] = zone["name"]
        ships = directory / "ship_combat.json"
        if ships.is_file():
            for arena in json.loads(ships.read_bytes()).get("arenas", []):
                zones[arena["zone_id"]] = arena["scene"]
        for path in sorted((directory / "fights").glob("*.json")):
            place = json.loads(path.read_text(encoding="utf-8")).get("place") or {}
            if place.get("arena") and place.get("zone") is not None:
                zones[place["zone"]] = place["arena"]
                if place.get("jump_rail"):
                    rails.add(place["zone"])
    return zones, rails


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--content", type=Path, action="append",
                        help="content folder(s) to read zones from (default: the repo content and the newest run content)")
    parser.add_argument("--lab", type=Path, default=LAB, help="private lab inputs")
    parser.add_argument("--catalog", type=Path, help="asset catalog for the tested client")
    parser.add_argument("--assets", type=Path, help="directory for relative paths in the catalog")
    parser.add_argument("--obstacles", action="store_true", help="also bake placed collision, including bridge decks")
    parser.add_argument("--bin-dir", type=Path, default=TOOLS / "target/release",
                        help="folder containing osfr-terrain.exe")
    parser.add_argument("--out", type=Path, help="grid directory (default: lab/terrain)")
    parser.add_argument("--zone", type=int, help="only build this zone, leaving other grids untouched")
    parser.add_argument("--cell", help="metres per cell (default: 1 for rail approaches, 2 otherwise)")
    args = parser.parse_args()
    content = args.content or [TOOLS / "data/content"] + sorted(
        (args.lab / "reports").glob("*/content"), key=lambda p: p.stat().st_mtime)[-1:]
    zones, rails = zones_from(content)
    zones.setdefault(0, "FabledRealms")
    if args.zone is not None:
        if args.zone not in zones:
            parser.error(f"zone {args.zone} is not named in the selected content")
        zones = {args.zone: zones[args.zone]}
    binary = args.bin_dir / "osfr-terrain.exe"
    if not binary.is_file():
        sys.exit(f"{binary} is missing: build it with scripts/cargo.ps1 build --release --bin osfr-terrain")
    catalog = args.catalog or args.lab / "manifests/rust-asset-catalog.tsv"
    assets = args.assets or args.lab / "extracted/client-assets"
    failed = 0
    for zone_id, name in sorted(zones.items()):
        cell = args.cell or ("1" if zone_id in rails else "2")
        command = [str(binary), "--catalog", str(catalog), "--assets", str(assets), "--chunks", name,
                   "--zone", str(zone_id), "--out", str(args.out or args.lab / "terrain"), "--cell", cell]
        if args.obstacles:
            command.append("--obstacles")
        if zone_id == 0:
            command += ["--check", str(TOOLS / "data/content/npc_spawns_extra.json")]
        result = subprocess.run(command, capture_output=True, text=True)
        print((result.stdout + result.stderr).strip())
        # A flat placeholder (an interior whose floor is model geometry) is
        # reported and skipped, not a failure.
        failed += result.returncode != 0 and "flat placeholder" not in result.stderr
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
