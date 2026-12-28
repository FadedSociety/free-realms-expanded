"""T449: bind every placed exploration coin to its collection entry; run with python -I.

Writes prototype/osfr-tools/data/content/collection_coins.json from our coin spawn rows, our
collection catalogue and pinned read-only reference commits (AGPL data rows only, no code copied).
Pairing rules, in order:
1. Lxzxrus base files, Id -> CollectionEntryId (Sunstone Valley excepted: invented ids there).
2. Lxzxrus 65ec688 playtest re-pairs (unmerged branch), for coins we place.
3. Sunstone Valley from Sanctuary, with its 311/312 tier swap undone; it alone places the 8th coins.
4. Snowhill from original playthroughs: the previous id order did not follow the pickups.
5. Named landmarks and filmed sites, retaining each entry's prior binding for authored worlds.
collection_id is always the catalogue owner of the entry; tier always comes from our row's name.
"""
import argparse
import json
from pathlib import Path
import subprocess

PROJECT = Path(__file__).resolve().parents[1]
CONTENT = PROJECT / "prototype/osfr-tools/data/content"
REFS = PROJECT.parent / "lab/references"
LXZ, LXZ_BASE, LXZ_FIX = "Lxzxrus-Free-Realms-Server", "37ef175", "65ec688"
SANCTUARY, SANCTUARY_REV = "Sanctuary-main-20261019", "10f129e"
SANCTUARY_COINS = "src/Resources/CollectionCoins.json"
NODES = "src/Resources/CollectionNodeSpawns/1/"
FIX_DOC = "docs/research/exploration-collections.md 'Checked in game'"
FIX_CHECK = f"{FIX_DOC}: playtester named each coin's place from the original game's guides and videos"
# Our row's name_string_id: client locale 386170 "Rare Exploration Coin", 4412 "Elite Exploration Coin".
TIERS = {386170: "rare", 4412: "elite"}
# Coin rows with a null legacy_npc_id, keyed by the Lxzxrus spawn Id that places them (T479).
# Legacy Npc 4493 is a bear cub (our 100000004493), so Oberyn's coin has no Legacy id.
LXZ_ONLY = {9700004493: 4493}
# Locale names: 265-276 "<place> Rare Exploration", 284-291 "<place> Elite Exploration",
# 311 = 3795 "Sunstone Valley Rare Exploration", 312 = 3797 "Sunstone Valley Elite Exploration".
EXPLORATION = {c: "rare" for c in [*range(265, 277), 311]} | {c: "elite" for c in [*range(284, 292), 312]}
# Sanctuary puts Rare-named Sunstone coins in 312 and Elite-named in 311; entries sit 8 apart.
SANCTUARY_UNSWAP = {311: 8, 312: -8}
FIXED_FILES = ("blackspore-exploration-coins-elite.json", "briarwood-exploration-coins-rare.json")
# Coins a community playtester checked: base file -> (commit, what it says the check was against,
# only these Ids or None for all). Community evidence, not 2014 evidence.
PLAYTEST = {
    "seaside-exploration-coins-rare.json":
        ("301380a", "commit message: playtester matched each coin to the wiki's directions", None),
    "shrouded-glade-exploration-coins-rare.json":
        ("e1dbdae", "commit message: playtester says the Rare coins were right (no basis named)", None),
    "shrouded-glade-exploration-coins-elite.json":
        ("e1dbdae", "commit message: playtester checked each coin against the original game's videos", None),
    "blackspore-exploration-coins-rare.json":
        ("e49e395", "commit message: playtester swapped 2111 and 2114 back, as the original game's guides show",
         {2111, 2114}),
    "briarwood-exploration-coins-rare.json": (LXZ_FIX, FIX_CHECK, None),
    "briarwood-exploration-coins-elite.json": (LXZ_FIX, FIX_CHECK, None),
    "blackspore-exploration-coins-elite.json": (LXZ_FIX, FIX_CHECK, None),
}

# Legacy id, or the full actor guid for a placement without one. Match the player's
# minimap at pickup, not the route's starting point or the order in the guide.
SNOWHILL = {
    4434: (2018, "5_7sO6sWn5g 42s"),
    4435: (1948, "HbE2tt4aMAg 32s (Rare prompt)"),
    4436: (1950, "ZZc9_Rx2_ZE 32s"),
    4437: (2017, "R0F3breqLUc 24-30s; wstXCsranVg 230s (R: mine interior by miner 3680, not a surface match)"),
    4438: (2016, "gEi7O6pbnQQ 24s"),
    4439: (1935, "_a9VF878icg 24s"),
    4440: (2019, "YxvolFOnaJM 116s"),
    4441: (2014, "VbQdQrHe-bM 32s"),
    4442: (2013, "NTph7dAxMyw 24-28s"),
    4443: (1949, "GuCIu1IFgs0 48s"),
    4444: (2015, "yzP9I27aJB8 44s"),
    100000095452: (1947, "v1bVCKWiSvw 24-26s; m4s3Lb7y4Xs 232s"),
    100000095453: (2012, "2ucZOGo6pq8 46-48s; H4A3c8JA6Ok 42s; DeUkWbHtKDk 34s"),
}


# Match the retail catalogue's named landmarks to actors, independently of spawn order.
# These observations supersede the original provisional bindings, not the players' saves.
LANDMARKS = {
    2090: (2048, "Off The Wall. Hank Highjump launch pad; 4Y2sOrvk1Lo 24-26s."),
    2091: (2049, "Down By The Sea. Tree below the launch pad by the sea; hSUL9DiG9k8 18-20s."),
    2092: (2053, "Oceanfront Property. Bridge north of the Luxurious Homes (Sundancer); B0MJB_43Mys 48-58s."),
    2093: (2050, "Cliff Diving. Offshore arch west of the homes; h8cat5auEqA 50-56s."),
    2094: (2052, "Sea-cret Spot. Swim southeast from the arch to the cliff near the dojo; uhM3h5OTPNk 42-48s."),
    2095: (2051, "Up Sandy Rocks. Seaside ridge above the suspension bridge; 5wPWW4obhSw 174-180s, player -998/-1000, named pickup."),
    2096: (2046, "Water Off The Beach. Post Office waterfall near Enve LeStamp; nML-OqGdS7I 18-24s."),
    2101: (2047, "Just Hanging Out. Palm near the Pet Center by Tazinna; 1gt4j8_A5Hc 42-50s."),
    2103: (1940, "Two Trees. Between the pair of trees above the warpstone; 0KZmiiv707M 20-30s, ii3sbIqPM_U 12-20s."),
    2104: (1969, "Snowy Peaks. Brewery overlook; vdnGQfKZEpQ 48-52s."),
    2105: (2022, "Wugachug Lookout. Hill northwest of the warpstone; lO-Y93qFcgA 22-24s."),
    2106: (1968, "The Ledge of Relaxation. Ledge west of the warpstone; 4Jrh9LNnFII 17-18s."),
    2107: (2021, "Rabbit Rinsing. In the west river waterfall; 2GoLGmioef8 26-30s, QRvzf2pn6qA 36-40s."),
    2108: (2020, "Pine For Cover. Tree ledge east of the warpstone; 3RTWouOotsQ 16-18s."),
    2109: (2023, "Stage Presence. Roof over the drums, amp and singers; FMJhD6JeqqA 16-20s, player 79/-407."),
    2110: (2024, "Wugachug Spy Spot. Fir above Chugawoot Farm behind Shifty; _4vPHcFOSG0 76-104s, player 118/-330."),
    2113: (1960, "Mortal Resting Place. Inside the tent beside Janica, bw_tent_01 within 0.3 m; G9omVEA-uVQ 32-38s."),
    2117: (1962, "Ghastly Mining. Southern cliff past the spectres and planks above Haunted Mines; FUYwlM8oykw 42-74s and Blackspore Rare walkthrough."),
    2122: (1963, "Beyond Watchful Eyes. Far northern cove around the wall beyond the tree roots; BE5CPKyYu6k 46-50s."),
    2302: (2056, "Party Tent. Tent beside Sugaboo; HO9U3RD8Zu4 16-18s."),
    2303: (1971, "A Sunny Harvest. Northwest sunflower patch; xegFab8oaRk 28-30s."),
    2304: (1941, "Rooted grip. Western tree roots; Oa-JwM60kJQ 26-28s."),
    2305: (2057, "I Stand Alone. Solitary tree on the outer bank; JMmHnklaj5Y 14-18s."),
    2306: (1970, "Under the over. North bridge; FOJVb7GWaag 11-12s."),
    2307: (2055, "Up The Tree. Westernmost tree above the roots; CK-yDBVnOO8 16-28s."),
    2308: (2058, "24 Hour Shade. Outer river by the launch pad east of Joona; KKhn_Dw9s10 22-28s."),
    2309: (2054, "A Hilly Hiding Place. High northern ledge above the launch pads; 2zl_IwuD2WI 46-52s."),
    2473: (1955, "Over the Rainbow. Western moat waterfall; Hz7CY5zZ7MI 28-34s."),
    2474: (2060, "Spying On The Warriors. Inner circle by the Royal Guards; 5RAOH7l2x_A 46s."),
    2475: (2059, "Sunset Cliffs. Cliffs west of the barracks overlook."),
    2476: (2062, "Shallow Water. Water behind the ironworks by Steelbloom."),
    2477: (2063, "Tree Cover. Tree beyond the ironworks falls."),
    2478: (2064, "Left Falls. Waterfall east of the cavern entrance."),
    2479: (2061, "Up The Palace Walls. West palace wall opposite Anura; Z6RnQ9rEesQ 50-56s."),
    2480: (2065, "Darvon's Hook. Glowing crystal alcove left of the descent ramp; xiaSl00JgKU 6-14s and sNQUG-ushkE 116s."),
    2481: (1951, "Darvon's Spot. Rock dead end below the bridge; KKYXlYPkv2o 20-28s names the entry, sNQUG-ushkE 148s locates the end."),
    2482: (1952, "Break Free. Grate by the rope bridges; mu9Y82K62nk 8-12s, player -908/281, named pickup."),
    2483: (1936, "Break my Fall. Memorial Caverns waterfall near Lorna; g6mBk_gSfu4 12-18s."),
    2484: (2066, "A Small Cell. Under the walkway, behind cell bars; 8B_AYC7_x64 28-32s, JGD0bAuXsWY 20-24s."),
    4445: (2189, "Abandoned Mine. Rumble Ridge mine near Golmie and Junkmaker Jort; Mgm7Ux7ee9k 16-20s."),
    4446: (2188, "Wheelie Pete's Roadhouse. FabledRealmsAreas.xml AMB_Emit_Roadhouse_Sign, Wheelie Pete nearby; GWo-qqBTpc4 14s."),
    4447: (2202, "Vulture Alley. Cluster of vulture_sunstone.adr actors within 10 m."),
    4448: (2191, "The Dig. Excavation near Sarkin Stonehearth; 213L7Tb9VH8 26-30s."),
    4449: (2201, "Glimmerdeep Pass Overlook. Overlook by the lone tree; OHK-te7s4mo 60-64s, GWo-qqBTpc4 46s."),
    4450: (2196, "Sandspear's Stand. Sandspear and the Sandscale Hunters by the camp."),
    4451: (2192, "Scorch Stream Falls. FabledRealmsAreas.xml AMB_Emit_Waterfall_01; GWo-qqBTpc4 54-56s."),
    4452: (2197, "The Scrap Yard. Robgoblin Mechanics at Scrapmaster Fizzbang."),
    4453: (2193, "Mystical Barrier. Western approach to Pony Vale, across the ridge from Scorch Stream Falls."),
    4454: (2203, "Sandscale Tribal Lands. Sandscale Hunter and Magus encampment; GWo-qqBTpc4 82-84s."),
    4455: (2199, "Skullz Base Camp. Skullz Commander, Thug and Hooligan within 12 m."),
    4461: (2194, "Sunstone Arch. Sunstone entrance by sv_entryway_01.adr and sv_sunstone_pedestal_01.adr."),
    4462: (2200, "Drakewind Peak. Peak above the river; pLF-dUhMFWs 560s, GWo-qqBTpc4 108-110s."),
    4463: (2190, "Noggle's Retreat. Immediately beside Noggle Cogloose on the riverbank."),
    4465: (1979, "Towering the Toll. Bridge ledge over the toll; pJvMVeiQjZ0 56-60s."),
    4467: (1978, "Spying on Bandits. Gully near the bandits; 6jWn5VyGpDI 62-68s."),
    4470: (1981, "Tent Dent. Tree behind Isabella and Carson; XmiKAhIfnN0 56-60s."),
    4471: (1980, "Ancient Dig Site. Ruins between Merry Vale and Seaside, northwest of Greenwood warpstone."),
    4473: (1944, "Shepherd's Watch. Hills above Farnum; gABqZqRk8X4 42-46s."),
    4474: (1975, "Serpent's Climb. Ridge east of Stillwater Crossing; zNjQRcQr1RQ 84-90s."),
    4477: (1943, "Wildwood Shroud. Wildwood Speedway overlook; JkZkigR15ZI 40-42s."),
    4478: (1977, "Peace of Mind. Mountains east of the river cove; oqs7iyh3sy4 57-63s."),
    4479: (1976, "Atop Spore Flow. Hill opposite Passwind; KiEsiktDMcA 42-45s."),
    4480: (1974, "Pixiewood Stare. Hill east of the Sanctuary warpstone; wnEIStlFRzQ 34-38s."),
    4481: (1946, "Tin Man's Nest. Dartmoor Quarry overlook; 6aU4A97LA-0 32-36s."),
    4482: (1988, "Merry Notch. Notch north of Merry Vale, southwest of the Roadhouse."),
    4484: (1989, "Gazing Beyond. Hill southwest of Wanderwings; bm8_6GqwOfA 76-80s."),
    4485: (1987, "A Path Less Traveled. Rocky path west of the bridge south of Wugachug."),
    4488: (1985, "Swimmer's Haven. Upstream river bank below the falls; P_LGMIFDMdo 27-30s."),
    4489: (1983, "Rushing Twin Falls. Between the cascades by Shrouded Glade; nG6UWDKrxx0 30-34s."),
    4490: (1984, "Rocking the River. Rock at the river crossing; I0TICcmk4nQ 10-12s."),
    4491: (1982, "Perfect Robgoblin View. Hill over Robgoblin Treasure Trove; cffN4ftLSHI 42-46s."),
    4492: (1945, "Troll Scope. Overlook at Forest Troll Village; huZ4Hl_YSIc 34-38s."),
    36196: (2195, "The Great Rift. Waterfall ledge below sv_bridge_rock_small_01; xFyMZdlwfeM 92-114s, player 623/2395 reports already collected."),
    36199: (2198, "Drake Boneyard. High bone field by Quetzalcoatl, two gw_bones_01.adr props within 15 m; GWo-qqBTpc4 116-124s."),
}
# Additional placements: the actor's own source carries the measured minimap and video.
FILMED_SITES = {
    9700004496: (1953, "Free Realms Wikibase: Sanctuary Rare Exploration, Pixiewood Mist location hint."),
    9700004497: (1954, "Free Realms Wikibase: Sanctuary Rare Exploration, A Royal way in location hint."),
    9700004498: (1986, "Free Realms Wikibase: Wilds Northwest Rare Exploration, Bridge View location hint."),
}
# Only the overlapping LANDMARKS have this additional playtest evidence.
CHECKED_SETS = {
    266: "Sanctuary Rare Exploration",
    270: "Wugachug Rare Exploration",
    271: "Merry Vale Rare Exploration",
    273: "Wilds Southeast Rare Exploration",
    274: "Wilds Southwest Rare Exploration",
    275: "Wilds Northeast Rare Exploration",
    276: "Wilds Northwest Rare Exploration",
    285: "Wugachug Elite Exploration",
    290: "Merry Vale Elite Exploration",
    291: "Sanctuary Elite Exploration",
}


def git(repo, *args):
    run = subprocess.run(["git", "-C", str(REFS / repo), *args], capture_output=True, check=True)
    return run.stdout.decode("utf-8-sig")


def rows(repo, rev, path):
    return json.loads(git(repo, "show", f"{rev}:{path}"))


def cite(repo, rev, path, **fields):
    return f"../lab/references/{repo}@{rev} {path} " + " ".join(f"{k}={v}" for k, v in fields.items())


def main(out):
    spawns = json.loads((CONTENT / "npc_spawns_extra.json").read_text(encoding="utf-8"))["records"]
    coins = {r["legacy_npc_id"] or LXZ_ONLY.get(r["spawn_guid"], r["spawn_guid"]): r
             for r in spawns if r.get("name_string_id") in TIERS}
    catalogue = json.loads((CONTENT / "collection_catalogue.json").read_text(encoding="utf-8"))
    owner = {e["id"]: c["id"] for c in catalogue["collections"] for e in c["entries"]}

    bound = {}  # coin id -> (entry id, sources)
    claims = []  # (entry id, coin id, evidence) for every source row, kept for gap reasons
    files = [p for p in git(LXZ, "ls-tree", "--name-only", LXZ_BASE, NODES).split()
             if p.endswith(("-exploration-coins-rare.json", "-exploration-coins-elite.json"))]
    assert len(files) == 18, files
    file_ids = {}  # source file -> every coin Id it holds, at either Lxzxrus commit
    sunstone = {}  # coin id -> Lxzxrus own entry id and its evidence, a cross-check only
    for path in files:
        name = path.rsplit("/", 1)[1]
        for row in rows(LXZ, LXZ_BASE, path):
            coin, entry = row["Id"], row["CollectionEntryId"]
            file_ids.setdefault(name, set()).add(coin)
            evidence = cite(LXZ, LXZ_BASE, path, Id=coin, CollectionEntryId=entry)
            if name.startswith("sunstone-valley-"):
                sunstone[coin] = (entry, evidence)
                continue
            claims.append((entry, coin, evidence))
            bound[coin] = [entry, [{"kind": "lxzxrus", "evidence": evidence}]]
    for name in FIXED_FILES:
        for row in rows(LXZ, LXZ_FIX, NODES + name):
            coin, entry = row["Id"], row["CollectionEntryId"]
            evidence = cite(LXZ, LXZ_FIX, NODES + name, Id=coin, CollectionEntryId=entry)
            claims.append((entry, coin, evidence))
            file_ids[name].add(coin)  # 65ec688 adds 4493, Oberyn's coin
            if coin in coins:
                bound[coin] = [entry, [{"kind": "lxzxrus", "evidence": evidence}]]
    for row in rows(SANCTUARY, SANCTUARY_REV, SANCTUARY_COINS):
        coin, collection = row["NpcDefinitionId"], row["CollectionId"]
        entry = row["EntryId"] + SANCTUARY_UNSWAP.get(collection, 0)
        evidence = cite(SANCTUARY, SANCTUARY_REV, SANCTUARY_COINS, NpcDefinitionId=coin,
                        CollectionId=collection, EntryId=row["EntryId"])
        if collection in SANCTUARY_UNSWAP:
            evidence += " (tier swap undone)"
        claims.append((entry, coin, evidence))
        if coin in sunstone:
            # Lxzxrus own ids 90001-90008 / 90011-90018 stand for entries 2188-2195 / 2196-2203.
            own, cross_check = sunstone.pop(coin)
            assert entry == own - (90001 - 2188 if own < 90011 else 90011 - 2196), (coin, entry, own)
            bound[coin] = [entry, [{"kind": "sanctuary", "evidence": evidence},
                                   {"kind": "lxzxrus", "evidence": f"{cross_check} (cross-check)"}]]
        elif collection in SANCTUARY_UNSWAP and coin in coins:  # e3deee7's 8th Sunstone coins: no Lxzxrus row
            bound[coin] = [entry, [{"kind": "sanctuary", "evidence": evidence}]]
    assert not sunstone, f"Sunstone coins Sanctuary does not pair: {sorted(sunstone)}"
    for coin, (entry, _) in SNOWHILL.items():
        bound[coin] = [entry, list(coins[coin]["source"])]
    # The previous actor belongs to the *entry*, not to the new site. Keep that
    # identity for admins who moved the old coin or supplied a previously absent one.
    previous = {entry: {"spawn": coins[coin]["spawn_guid"]} for coin, (entry, _) in bound.items()}
    for coin, (entry, guide) in LANDMARKS.items():
        bound[coin] = [entry, [{"kind": "landmark", "evidence": f"Id={coin}: {guide}"}]]
    for coin, (entry, hint) in FILMED_SITES.items():
        video = next(s for s in coins[coin]["source"] if s["kind"] == "video")
        bound[coin] = [entry, [video, {"kind": "wiki", "evidence": hint}]]
    assert bound.keys() == coins.keys(), bound.keys() ^ coins.keys()

    playtest = {}
    for name, (rev, where, only) in PLAYTEST.items():
        for coin in file_ids[name]:
            if only is None or coin in only:
                playtest[coin] = f"../lab/references/{LXZ}@{rev} {where}"

    for coin, (_, guide) in SNOWHILL.items():
        playtest[coin] = f"Original Snowhill playthrough: {guide}"
    for coin, (entry, _) in LANDMARKS.items():
        collection = owner[entry]
        if collection in CHECKED_SETS:
            date = "2026-10-24" if collection in (266, 291) else "2026-10-27"
            playtest[coin] = (f"Lxzxrus 8531c6d, {CHECKED_SETS[collection]} ({date}); "
                              "corroborated by the archived Wikibase route.")
    records = []
    for coin, (entry, source) in bound.items():
        row, tier = coins[coin], TIERS[coins[coin]["name_string_id"]]
        assert EXPLORATION.get(owner.get(entry)) == tier, (coin, entry, tier)
        record = {"spawn_guid": row["spawn_guid"], "legacy_npc_id": row["legacy_npc_id"], "tier": tier,
                  "collection_id": owner[entry], "entry_id": entry}
        pairing = "id-order"
        if coin in LANDMARKS or coin in FILMED_SITES:
            record["previous_binding"] = previous.get(entry, "unplaced")
            pairing = "landmark"
        if coin in playtest:
            pairing = "playtest"
            source.append({"kind": "playtest", "evidence": playtest[coin]})
        records.append({**record, "pairing": pairing, "source": source})
    records.sort(key=lambda r: r["spawn_guid"])
    by_entry = {r["entry_id"]: r for r in records}
    assert len(by_entry) == len(records), "an entry is bound twice"

    def reason(entry):
        unplaced = [e for c_entry, coin, e in claims if c_entry == entry and coin not in coins]
        if unplaced:
            return f"a source places a coin we do not: {unplaced[0]}"
        taken = [(coin, e) for c_entry, coin, e in claims if c_entry == entry]
        if taken:
            coin, evidence = taken[0]
            return f"no coin left for it: {evidence} pairs coin {coin} here; these rules bind it to {bound[coin][0]}"
        return "no coin in any source"

    gaps = [{"collection_id": c["id"], "entry_id": e["id"], "reason": reason(e["id"])}
            for c in catalogue["collections"] if c["id"] in EXPLORATION
            for e in c["entries"] if e["id"] not in by_entry]

    def full(repo, rev):
        return git(repo, "rev-parse", rev).strip()

    document = {
        "schema_version": 1,
        "pickup_range": 12.0,
        "provenance": {
            "generator": "scripts/build_collection_coins.py (python -I)",
            "license": "AGPL data rows only, no code copied",
            "coins": "npc_spawns_extra.json rows named 386170 (rare) or 4412 (elite); tier comes only from them",
            "catalogue": "collection_catalogue.json; collection_id is always the entry's owner",
            "lxzxrus_base": f"lab/references/{LXZ}@{full(LXZ, LXZ_BASE)} {NODES}*-exploration-coins-*.json",
            "lxzxrus_fixes": f"lab/references/{LXZ}@{full(LXZ, LXZ_FIX)} {', '.join(FIXED_FILES)}"
                             " (unmerged branch origin/collections/exploration-fixes; row 4493 is our spawn 9700004493)",
            "sanctuary": f"lab/references/{SANCTUARY}@{full(SANCTUARY, SANCTUARY_REV)} {SANCTUARY_COINS},"
                         " Sunstone Valley only, its 311/312 swap undone (entry -8 into 311, +8 into 312)",
            "pairing": "playtest: original Snowhill footage or a community playtest against the basis its source"
                       " names; landmark: reconstructed from a named site, guide or video; id-order: unchecked (R)",
            "landmarks": "Entry names: client Global.Text via the collection catalogue. Actor positions: "
                         "npc_spawns_extra.json. Guides: Free Realms Wikibase FR Collection pages by set "
                         "(fanbyte-fr-full-20261112). Video ids and seconds refer to original playthroughs. "
                         "X increases north, Z east.",
            "playtests": "Lxzxrus-Free-Realms-Server-20261102@8531c6dca28b1927886924aad7e0d845261cd44c "
                         "docs/research/exploration-collections.md, Checked in game. Community observations, "
                         "not retail coordinates.",
            "pickup_range": f"(R) Sanctuary@{SANCTUARY_REV} src/Sanctuary.Game/Zones/BaseZone.cs:909"
                            " CollectionCoin InteractRange 12; not recovered from the client",
        },
        "records": records,
        "gaps": {"entries_without_coin": gaps, "notes": []},
    }
    with open(out, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(json.dumps(document, indent=2) + "\n")
    print(f"{out}: {len(records)} coins, {len(playtest)} playtest, gaps {[g['entry_id'] for g in gaps]}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Generate exploration coin bindings from pinned sources.")
    parser.add_argument("--references", type=Path, default=REFS, help="directory containing the reference checkouts")
    parser.add_argument("--output", type=Path, default=CONTENT / "collection_coins.json",
                        help="write here instead of replacing the shipped bindings")
    args = parser.parse_args()
    REFS = args.references
    main(args.output)
