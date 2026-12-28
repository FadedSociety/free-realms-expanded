# The Treasure War movie

`game_treasurewar.as` is the whole movie: one frame of ActionScript 2 that draws the table, asks
the client for card pictures and words by id, and talks to the server over the Flash minigame
channel. The server side is `prototype/osfr-tools/src/treasure_war_table.rs`, which lists the
messages.

Retail played Treasure War in a card client built into the game, on data only its own servers
held. That data is gone, so this movie and the server's rules stand in for it. The look is ours,
not retail's.

## Build

    python -I build.py <java> <ffdec-cli.jar> <out>/game_treasurewar.gfx

Use absolute paths. `build.py` writes an empty one-frame SWF 8 and has JPEXS FFDec compile the
script into it. The output is a client asset: it goes into the launcher's fill pack, and is never
committed here.

## Status

The rebuilt movie runs in the client from Games → Treasure War and from Jackson Strongarm.
A private playtest must pair the new fill pack with its updated `Assets_manifest.txt` row and
an open `treasure_war.json` in the local server copy. Build the debug launcher with
`OSFR_PLAYTEST_PACK_SHA256` set to that pack’s SHA-256 and put the digest and numbered pack
filename on separate lines in the client's `osfr-fill.txt`. Use an isolated `Play.cmd` profile
for both AppData paths, with the launcher, client and server in its `FreeRealmsExpanded` folder.
The public pack still contains an older movie. Keep the release content closed until the
compatible pack and its manifest row are distributed together.
