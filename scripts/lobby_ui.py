"""Build a new private UI/ScriptsBase.bin from the player's Windows client.

    python -I lobby_ui.py <original ScriptsBase.bin> <new ScriptsBase.bin>

CreateNewGameStart suspends LobbyGameList updates while editing the form.
Submit must resume that list, not EncounterGameList. Stop listening once
SelectGameYouAreIn has selected the host row, just as JoinGame does.
"""
import hashlib
from pathlib import Path
import struct
import sys


SOURCE = "d301f2c4206db9c2a5714d79b703914763383edd5918dd2087fcb6e1c661956d"


def defer_arena_map(chunk: bytes) -> bytes:
    """Let world arrival restore the HUD, not the closing arena's score movie."""
    # ScoreScreen.ExitScreen, Windows Lua 5.1. After LeaveMiniGameOrEncounter
    # the zone is still the arena. HUD:showMain would request overworld map
    # tiles for that arena. Keep the housing and soccer halftime paths intact.
    header = struct.pack("<III4B", 0, 199, 257, 0, 1, 0, 6)
    start = chunk.index(header + struct.pack("<I", 97)) + len(header)
    code = list(struct.unpack_from("<97I", chunk, start + 4))
    constants = start + 4 + 4 * len(code)
    marker = b"WAIT_FOR_SCORE_CLOSE\0"
    end = chunk.index(marker, constants) + len(marker)
    lines = end + 8  # nested function count, then line count
    scopes = lines + 97 * 4
    if chunk[constants:constants + 4] != struct.pack("<I", 46) or chunk[end:lines] != struct.pack("<II", 0, 97):
        raise ValueError("Unexpected ScoreScreen.ExitScreen layout")
    # r2 = HUD. Read self.lastGameType into r3. Types 10..13 (race,
    # derby, soccer, pirates) set HUD.mainShown = false and jump to the
    # existing cleanup; all in-place games still call HUD:showMain.
    guard = bytes.fromhex(
        "c6004600 5780cb01 16400180 57c0cb01 16c00080 57c0c701 "
        "16400080 1700cc01 16400080 8900c58d 16400180"
    )
    added = len(guard) // 4
    for pc in (62, 80):  # halftime and housing jumps cross the insertion
        code[pc] += added << 14
    code[82:82] = struct.unpack(f"<{added}I", guard)
    count = struct.pack("<I", len(code))
    # Extend both local lifetimes (self and exit) and retain source lines.
    local = bytearray(chunk[scopes:scopes + 38])
    for offset in (17, 34):
        struct.pack_into("<I", local, offset, len(code) - 1)
    return b"".join((
        chunk[:start], count, struct.pack(f"<{len(code)}I", *code),
        struct.pack("<I", 49), chunk[constants + 4:end],
        *(struct.pack("<Bd", 3, game) for game in (10, 11, 13)),  # k31 already holds 12
        chunk[end:end + 4], count, chunk[lines:lines + 82 * 4],
        struct.pack("<I", 248) * added, chunk[lines + 82 * 4:scopes],
        local, chunk[scopes + len(local):],
    ))


def _dock_offers(chunk: bytes) -> bytes:
    """Mirror the three MinigameStartScreen edits in lua_probe_overlay on stock Windows Lua 5.1."""
    # Only the pinned client layout. Keep the nested calendar callbacks intact,
    # including their debug records. Emit all three splices in one pass.
    data = memoryview(chunk)
    parts = []
    cursor = 0

    def splice(header, pool_size, pool_bytes, children_bytes, at, stop, line, registers, extra, hex_code):
        nonlocal cursor
        n = header[-1]
        base = chunk.index(struct.pack("<III4BI", 0, *header), cursor)
        code = base + 20
        pool = code + n * 4
        children = pool + pool_bytes
        lines = children + children_bytes
        locals_at = lines + 4 + n * 4
        if (struct.unpack_from("<I", data, pool)[0] != pool_size
                or struct.unpack_from("<I", data, lines)[0] != n):
            raise ValueError("Unexpected MinigameStartScreen layout")

        guard = bytes.fromhex(hex_code)
        added = len(guard) // 4
        delta = added - (stop - at)
        count = struct.pack("<I", n + delta)
        parts.extend((data[cursor:base + 15], bytes([registers]), count))
        if at == 27:  # Show's marketplace branch skips initial card setup.
            jump = code + 21 * 4
            if data[jump:jump + 4] != bytes.fromhex("16001480"):
                raise ValueError("Unexpected MinigameStartScreen.Show branch")
            parts.extend((data[code:jump], struct.pack("<I", 0x80140016 + (delta << 14))))
            code = jump + 4
        parts.extend((data[code:base + 20 + at * 4], guard, data[base + 20 + stop * 4:pool],
                      struct.pack("<I", pool_size + len(extra)), data[pool + 4:children]))
        for value in extra:
            if value is None:
                parts.append(b"\0")
            elif isinstance(value, bytes):
                parts.append(struct.pack("<BI", 4, len(value) + 1) + value + b"\0")
            else:
                parts.append(struct.pack("<Bd", 3, value))
        parts.extend((data[children:lines], count, data[lines + 4:lines + 4 + at * 4],
                      struct.pack("<I", line) * added, data[lines + 4 + stop * 4:locals_at + 4]))
        cursor = locals_at + 4
        for _ in range(struct.unpack_from("<I", data, locals_at)[0]):
            pos = cursor + 4 + struct.unpack_from("<I", data, cursor)[0]
            start, finish = struct.unpack_from("<II", data, pos)
            parts.extend((data[cursor:pos], struct.pack("<II", start + delta if start > at else start,
                                                       finish + delta)))
            cursor = pos + 8

    # Show: only a new, live, non-lobby Pirate map may arm this card.
    splice((43, 136, 0, 2, 0, 11, 194), 77, 1298, 121, 27, 27, 58, 11,
           (b"dockOfferId", None, b"IsInLobby", b"pcall", 13, b"GetMinigameId", 1032, 1033, 1034),
           "0980d3a6 85000900 86c05301 9c808000 9a400000 16000580 85001400 c6804f00 "
           "00010000 9cc08001 9a000000 16800380 1740d401 16000380 05011400 46815400 "
           "80010000 1cc18001 1a010000 16800180 57c0d402 16c00080 5700d502 16400080 "
           "1740d502 16000080 094081a6")
    # Hide: disarm before Pop or a flyout callback can re-enter OnRewardsData.
    splice((150, 256, 0, 3, 0, 7, 206), 65, 1106, 104, 0, 0, 152, 7,
           (b"dockOfferId",), "c5c00000 c900d0a0")
    # OnRewardsData: replace only GetRewardsData; the ordinary Invoke remains.
    # Return before Invoke on the invalidated, detached movie.
    splice((652, 658, 0, 1, 0, 6, 14), 8, 145, 4, 3, 5, 655, 11,
           (b"dockOfferId", b"pcall", b"GetMinigameType", b"GetMinigameId", 13, None, -1, 0,
            b"m_Enabled", b"visible", b"Ui", b"IsInLobby", b"Context", b"block", b"Client",
            b"ContextDepth", 1, b"IsCurrent", b"CONTEXT_HIDE", b"ScoreScreen", b"screenShown",
            b"ActivityPortal", b"isShown", b"MinigameDetail", b"BrowserV2", b"MiniGameStatusHandler",
            b"dontShowMain", b"Hide", 2, b"currentMiniGameType", b"HUD", b"showMain"),
           "46c04100 54008000 8b804000 9c400001 86004200 9a000000 16001880 c5400200 "
           "06814200 40010000 dcc08001 45410200 86c14200 c0010000 5cc18001 da000000 "
           "16400180 5a010000 16c00080 17004302 16400080 57800003 16001480 09404384 "
           "da000000 16401380 5a010000 16c01280 17804302 16401280 17804303 16c01180 "
           "18408087 16401180 c6c14100 d4018003 17c0c303 16401080 c6014400 da010000 "
           "16800f80 c6414400 da010000 16c00e80 c5810400 c6c1c403 dc818000 da410000 "
           "16800d80 c5010500 c641c503 da410000 16800c80 c5810500 c6c1c503 1700c603 "
           "16800b80 c5010500 cb41c603 46824600 dc818001 da010000 16000a80 c5c10600 "
           "c601c703 da410000 16000980 c5410700 c681c703 da410000 16000880 c5c10700 "
           "c641c403 da410000 16000780 c5010800 c641c403 da410000 16000680 c5410800 "
           "c681c803 da410000 16000580 cbc14800 41020900 82020000 dc410002 c5810500 "
           "c6c1c503 17c0c303 16c00280 c6414400 da410000 16000280 c5410800 c681c803 "
           "da410000 16000180 c5410800 c981c392 c5810900 cbc1c903 dc410001 1e008000")
    parts.append(data[cursor:])
    return b"".join(parts)


def flash_sound_commands(chunk: bytes) -> bytes:
    """Route old FR_event sound commands through the client's tracked emitters."""
    # Windows Lua 5.1 leaf functions; equivalent source in lua_probe_overlay.py.
    # The legacy Ui.PlaySound is absent. Numeric IDs use PlayMiniGameSound
    # (including volume and StopAllSounds); DockOver etc. use HUD:PlaySound.
    def callback(line, last, args, stack, instructions, strings):
        code = bytes.fromhex(instructions)
        count = len(code) // 4
        return b"".join((
            struct.pack("<III4BI", 0, line, last, 0, args, 0, stack, count), code,
            struct.pack("<I", len(strings)),
            *(struct.pack("<BI", 4, len(key) + 1) + key + b"\0" for key in strings),
            struct.pack("<II", 0, count), struct.pack("<I", line + 1) * count,
            struct.pack("<II", 0, 0),  # no debug locals or upvalues
        ))

    play = callback(636, 640, 3, 10,
        "c5000000 00010000 dc800001 da000000 16800280 05410000 06814002 "
        "45c10000 4b01c102 c0018001 05020000 40028000 1c020001 5c810000 "
        "09410100 16c00080 05410100 0b814102 80010000 1c418001 1e008000",
        (b"tonumber", b"MiniGameFlash", b"sounds", b"UiSoundHandler",
         b"PlayMiniGameSound", b"HUD", b"PlaySound"))

    def control(line, last, name):
        return callback(line, last, 1, 5,
            "45000000 4b40c000 c5800000 00010000 dc000001 5c400000 1e008000",
            (b"UiSoundHandler", name, b"tonumber"))

    # MiniGameFlash.commands only. Leave the intervening stopAllSounds,
    # the separate *SoundEmitter commands and their bindings untouched.
    start = chunk.index(struct.pack("<III4BI", 0, 636, 640, 0, 3, 0, 11, 20))
    stop_all = chunk.index(struct.pack("<III", 0, 655, 657), start)
    pause = chunk.index(struct.pack("<III", 0, 659, 662), stop_all)
    end = chunk.index(struct.pack("<III", 0, 667, 669), pause)
    return b"".join((chunk[:start], play, control(641, 645, b"StopSound"),
                     chunk[stop_all:pause], control(659, 662, b"PauseSound"),
                     control(663, 666, b"ResumeSound"), chunk[end:]))


def stable_frame_updates(chunk: bytes) -> bytes:
    """Match the mutation-safe OnUpdate in lua_probe_overlay.py."""
    # A tutorial's closing tween removes itself, then schedules HUD tweens.
    # Inserting those can rehash UpdateList and invalidate pairs' current key.
    # Replace only @update.lua, a complete unit with one nested function.
    start = chunk.index(b"\x0c\0\0\0@update.lua\0")
    end = chunk.index(b"\x0e\0\0\0@delegate.lua\0", start)
    if end - start != 381:
        raise ValueError("Unexpected frame dispatcher layout")

    # Lua 5.1, little-endian Windows, 32-bit size_t. The two scratch tables
    # are private upvalues, reused across frames. Snapshot first, then clear
    # each slot and invoke only the same still-registered handler.
    init = bytes.fromhex(
        "0a000000 07000000 0a000000 4a000000 a4000000 00000000 00008000 87400000 1e008000"
    )
    update = bytes.fromhex(
        "01000000 45400000 85800000 5c000101 16400180 0cc04000 84010000 c4018000 "
        "00020002 c9410100 89010200 61800000 16c0fd7f 41c00000 80000000 c1c00000 "
        "60800380 44010000 46018102 84018000 86010103 c4010000 04028000 43028004 "
        "09024102 c9410202 c5810000 c6418103 17808103 16400080 cb414103 dc410001 "
        "5fc0fb7f 1e008000"
    )

    def text(key):
        return struct.pack("<BI", 4, len(key) + 1) + key + b"\0"

    return b"".join((
        chunk[:start + 16],  # source name
        struct.pack("<II4BI", 0, 0, 0, 0, 2, 3, 9), init,
        struct.pack("<I", 2), text(b"UpdateList"), text(b"OnUpdate"),
        struct.pack("<I", 1),  # one child, capturing names and handlers
        struct.pack("<III4BI", 0, 3, 16, 2, 0, 0, 10, 34), update,
        struct.pack("<IBd", 6, 3, 0), text(b"pairs"), text(b"UpdateList"),
        struct.pack("<BdB", 3, 1, 0), text(b"Update"),
        struct.pack("<II34I", 0, 34, 4, 5, 5, 5, 5, 6, 7, 7, 7, 7, 7, 5, 7, 9, 9, 9, 9,
                    10, 10, 10, 10, 11, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 9, 16),
        bytes(8),  # no debug locals or upvalue names
        struct.pack("<I9I", 9, 1, 1, 2, 2, 16, 16, 16, 3, 16), bytes(8),
        chunk[end:],
    ))


def build(source: Path, output: Path) -> None:
    chunk = source.read_bytes()
    if hashlib.sha256(chunk).hexdigest() != SOURCE:
        raise ValueError("Expected the original Windows UI/ScriptsBase.bin")
    # Lua 5.1 string constants: type 4, 32-bit size including the trailing NUL.
    # Match adjacent constants in these two functions only; other gameDS
    # references belong to the separate in-progress encounters list.
    old = b"\x04\x07\0\0\0gameDS\0"
    new = b"\x04\x08\0\0\0lobbyDS\0"
    for anchor in (
        b"EnableScriptEvents\0" + old + b"\x04\x13\0\0\0CreateNewLobbyGame\0",
        b"waitingForMyGameInDS\0\x01\x00\x04\x14\0\0\0DisableScriptEvents\0" + old,
    ):
        if chunk.count(anchor) != 1:
            raise ValueError("Unexpected Quickplay constant table")
        chunk = chunk.replace(anchor, anchor.replace(old, new), 1)
    # Keep the Windows Lua 5.1 instruction counts and line tables unchanged.
    # In LobbyGameListUpdated, branch to the existing waitingForMyGameInDS
    # test, not directly past it to the browser refresh (jmp +11 -> +0).
    # In ChatLog:AddMessage, queue msg (r3) until the chat movie loads.
    # The later display path applies MakeHtmlSafe; the global htmlSafe is nil.
    for before, after in (
        ("5c400002 16800280 46404100", "16c0ff7f"),
        ("c9828081 05430100 c9020382", "00038001"),  # getglobal r12 k5 -> move r12 r3
    ):
        window = bytes.fromhex(before)
        if chunk.count(window) != 1:
            raise ValueError("Unexpected Lua 5.1 instruction sequence")
        chunk = chunk.replace(window, window[:4] + bytes.fromhex(after) + window[8:], 1)
    chunk = _dock_offers(chunk)
    with output.open("xb") as dest:
        dest.write(stable_frame_updates(flash_sound_commands(defer_arena_map(chunk))))


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
