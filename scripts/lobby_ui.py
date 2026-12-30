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


def _communicator_claims(chunk: bytes) -> bytes:
    """Accept only a Claim, and leave the next row alone until the receipt."""
    # Communicator sends string types. tonumber("MOTD") and tonumber("Claim")
    # both yield nil, so the old OK button submitted the notice cookie as a gift.
    header = struct.pack("<III4BI", 0, 315, 350, 0, 4, 0, 8, 81)
    code = chunk.index(header) + len(header)
    start = code + 43 * 4
    pool = code + 81 * 4
    end = pool + 409
    old = bytes.fromhex("05410100 40010001 1c810001 45410100 85c10200 86014303 5c810001 17400102 16000180")
    if (chunk[start:start + len(old)] != old or struct.unpack_from("<I", chunk, pool)[0] != 22
            or chunk[end:end + 8] != struct.pack("<II", 0, 81)):
        raise ValueError("Unexpected Communicator acceptMessage layout")
    # pc 43..51: c != GaqTypes.Claim -> remove notice (57);
    # Context:GetBlocked() -> return (old 80); otherwise submit (52).
    ops = list(struct.unpack_from("<81I", chunk, code))
    guard = bytes.fromhex("05c10200 06014302 17000101 16400280 05810500 0bc14502 1c810001 1a410000 16c00680")
    ops[43:52] = struct.unpack("<9I", guard)
    # The MOTD cookie and a gift row can have the same numeric ID. Replace
    # only acceptMessage's removeMessageById with the typed loop in the
    # paired probe. denyMessage and other ID-only callers remain unchanged.
    remove = bytes.fromhex(
        "05010600 45410000 4641c602 1c010101 16c00380 46824604 17808004 16000380 "
        "45420100 86c24604 5c820001 85420100 c0028000 9c820001 17808204 16000180 "
        "45420000 4b02c704 c0028003 5c428001 1e008000 21810000 1640fb7f"
    )
    ops[57:61] = struct.unpack("<23I", remove)
    for pc in (5, 8, 10, 51):  # jumps crossing the longer removal
        ops[pc] += (len(ops) - 81) << 14

    extra = (b"Context", b"GetBlocked", b"ipairs", b"messages", b"type", b"gaqId", b"removeMessage")
    strings = b"".join(struct.pack("<BI", 4, len(s) + 1) + s + b"\0" for s in extra)
    count = struct.pack("<I", len(ops))
    lines = end + 8
    scopes = lines + 81 * 4
    local = bytearray(chunk[scopes:scopes + 60])
    for offset in (14, 28, 42, 56):  # a, b, c, d live through the last instruction
        struct.pack_into("<I", local, offset, len(ops) - 1)
    data = memoryview(chunk)
    return b"".join((
        data[:code - 5], bytes([12]), count, struct.pack(f"<{len(ops)}I", *ops),
        struct.pack("<I", 22 + len(extra)), data[pool + 4:end], strings,
        bytes(4), count, data[lines:lines + 57 * 4], struct.pack("<I", 337) * 23,
        data[lines + 61 * 4:scopes], local, data[scopes + len(local):],
    ))


def _lua51_width(chunk: bytes, width: int) -> bytes:
    """Translate only Lua 5.1 size_t string lengths between the compiler and Windows."""
    if (chunk[:8] != b"\x1bLua\x51\x00\x01\x04" or chunk[9:12] != b"\x04\x08\x00"
            or chunk[8] not in (4, 8) or width not in (4, 8)):
        raise ValueError("Incompatible Lua 5.1 chunk layout")
    data = memoryview(chunk)
    out = bytearray(chunk[:12])
    out[8] = width
    pos = 12

    def copy(size):
        nonlocal pos
        if pos + size > len(data):
            raise ValueError("Incomplete Lua 5.1 prototype")
        out.extend(data[pos:pos + size])
        pos += size

    def count():
        copy(4)
        return struct.unpack_from("<I", data, pos - 4)[0]

    def string():
        nonlocal pos
        size = int.from_bytes(data[pos:pos + chunk[8]], "little")
        pos += chunk[8]
        out.extend(size.to_bytes(width, "little"))
        copy(size)

    def prototype():
        string()
        copy(12)  # source lines, upvalues, parameters, varargs and stack
        copy(4 * count())
        for _ in range(count()):
            copy(1)
            tag = data[pos - 1]
            if tag == 4:
                string()
            elif tag in (0, 1, 3):
                copy((0, 1, 0, 8)[tag])
            else:
                raise ValueError("Unknown Lua constant type")
        for _ in range(count()):
            prototype()
        copy(4 * count())
        for _ in range(count()):
            string()
            copy(8)
        for _ in range(count()):
            string()

    prototype()
    if pos != len(data):
        raise ValueError("Trailing Lua prototype data")
    return bytes(out)


def _publish_helpers(module: bytes, ui, lua) -> bytes:
    """Complete the unpublished receiver. Never swap a table or run the initializer here."""
    digest = hashlib.sha256(module).hexdigest()
    if digest == "d94bf9147880859d8923958771c25b33029d0132e85d09dbfd294d3d622cee4a":
        owner, pc, children = b"NotificationHandler", 147, 2620
    elif digest == "cfdb89f259ba0b4916d90dec1c46425117cb8783e53f729e4acec1466ace3053":
        owner, pc, children = b"RacingTutorial", 96, 1566
    else:
        raise ValueError("Expected original Windows notification or racing module")

    # Compile only our added fields, not the client module. The child takes the
    # receiver as its vararg; no closure bindings may follow CLOSURE in the parent.
    added = lua.compile(ui._initializer(owner), name=b"@minigame/" + owner)
    child = _lua51_width(lua.globals()[b"string"][b"dump"](added), 4)[12:]
    meta = 4 + struct.unpack_from("<I", child)[0]
    if child[meta + 8:meta + 11] != b"\0\0\x02":
        raise ValueError("Expected independent Lua 5.1 initializer")

    # Both parents use R0 for the complete table and have two spare registers.
    # No jumps, locals or upvalues cross these SETGLOBALs. Append the child so
    # notification's four subsequent event exports retain their original indices.
    code = 20 + struct.unpack_from("<I", module)[0]
    n = struct.unpack_from("<I", module, code - 4)[0]
    kids = struct.unpack_from("<I", module, children)[0]
    lines = len(module) - 8 - 4 * n
    at = code + 4 * pc
    line = lines + 4 * pc
    call = struct.pack("<III", 36 | (1 << 6) | (kids << 14), 2 << 6,
                       28 | (1 << 6) | (1 << 14) | (2 << 23))
    count = struct.pack("<I", n + 3)
    data = memoryview(module)
    return b"".join((
        data[:code - 4], count, data[code:at], call, data[at:children],
        struct.pack("<I", kids + 1), data[children + 4:lines - 4],
        child, count, data[lines:line], module[line:line + 4] * 3, data[line:],
    ))


def _minigame_methods(stock: bytes, source: bytes, ui, lua):
    """Return isolated method replacements, not a client. Leave roster and legacy Go alone."""
    if hashlib.sha256(stock).hexdigest() != SOURCE:
        raise ValueError("Expected original Windows UI/ScriptsBase.bin")
    text = ui.patch(source)  # also checks the original probe digest
    dump = lua.globals()[b"string"][b"dump"]
    # Positions are in the pinned Windows file, not the probe's declaration
    # order. In particular Lobby.OnResize moved, and TutorialDialog occurs twice.
    changes = []
    for owner, methods in (
        (b"NotificationHandler", ((b"LoadingZone", 527764, 529093),
                                  (b"Open", 538086, 538301), (b"Close", 539350, 539698))),
        (b"MinigameDetail", ((b"Show", 1789406, 1790171),)),
        (b"Lobby", ((b"OnResize", 1911709, 1913948),)),
        (b"RacingTutorial", ((b"StartRacingBasics", 2045248, 2045424),
                             (b"StartRacingAdvanced", 2045424, 2045603),
                             (b"Hide", 2046572, 2047304))),
        (b"VehicleGarage", ((b"Show", 2148589, 2149602), (b"BuildNavigation", 2151278, 2152240),
                            (b"CheckBrowsers", 2152240, 2152950), (b"ModeSwitch", 2153428, 2155209))),
        (b"TutorialDialog", ((b"Hide", 2613256, 2613765), (b"OnUserEvent", 2615852, 2616297))),
    ):
        base = text.rindex(b"  " + owner + b" = {")
        limit = text.index(b"\n  }", base)
        for field, start, stop in methods:
            original = stock[start:stop]
            anchor = b"\n    " + field + b" = "
            if text.count(anchor, base, limit) != 1:
                raise ValueError(f"Ambiguous {owner!r}.{field!r} callback")
            first = text.index(anchor, base, limit) + len(anchor)
            last = text.index(b"\n    end", first, limit) + len(b"\n    end")
            if not text.startswith(b"function(", first):
                raise ValueError("Expected anonymous Lua method")
            # The wrapper returns a closure; never call the method during composition.
            line = struct.unpack_from("<I", original, 4)[0]
            wrapper = b"\n" * (line - 1) + b"return " + text[first:last]
            fn = lua.compile(wrapper, name=b"@minigame/" + owner)()
            chunk = _lua51_width(dump(fn), 4)
            # Inherit the original module's source name, not the compiler wrapper's.
            body = bytes(4) + chunk[16 + struct.unpack_from("<I", chunk, 12)[0]:]
            params = original[13] + (field == b"Hide")  # explicit lesson acceptance
            if body[12:15] != bytes((0, params, original[14])):
                raise ValueError(f"Unexpected signature for {owner!r}.{field!r}")
            if field == b"LoadingZone":
                # The deferred call is unchanged except for the compiler's line
                # numbers. Preserve its actual five words, zoneId binding and debug data.
                child = original[916:1049]
                end = body.index(b"\x07\0\0\0zoneId\0") + 11
                nested = body[end - len(child):end]
                if (nested[:4] != child[:4] or nested[12:94] != child[12:94]
                        or nested[114:] != child[114:]):
                    raise ValueError("Changed deferred zone notification")
                body = body[:end - len(child)] + child + body[end:]
            changes.append((owner, field, original, body))
    return changes, text


def _guard_racing_handlers(block: bytes) -> bytes:
    """Guard stock MiniGameHandler children 4..7. Requires the paired module 145."""
    # Only this contiguous block from module 136, never a recompiled OpenStartScreen:
    # the probe comparison found different code and constants despite the same Jobs threshold.
    if hashlib.sha256(block).hexdigest() != "76a3cf50e2036e0ec851b8b73ee2e38c0748c31c11cf3f7db7a8565fbeb16cf5":
        raise ValueError("Expected original Windows MiniGameHandler callbacks")

    data = memoryview(block)
    parts = []
    base = 0
    # Only self (R0) is live across these points. No edge crosses an insertion;
    # CancelPendingGame's jump *to* PC18 must land on the guard after its early return.
    for size, pc, method in (
        (1382, 11, b"CancelLesson"),  # EncounterCancelled, after the cancellation flag
        (1098, 18, b"CancelLesson"),  # CancelPendingGame, before native cancellation
        (377, 11, b"StartPending"),
        (1705, 0, b"NewOffer"),
    ):
        body = data[base:base + size]
        base += size
        n = struct.unpack_from("<I", body, 16)[0]
        pool = 20 + 4 * n
        k = struct.unpack_from("<I", body, pool)[0]
        scopes = size - 25  # one local named self, no upvalues
        lines = scopes - 4 * n
        # GETGLOBAL R1 RacingTutorial; TEST R1 false; JMP over the method;
        # SELF R1 R1 method; CALL R1 2 1. Only StartPending replaces a call:
        # jump past the original three native instructions if the helper ran.
        start = method == b"StartPending"
        ops = [
            5 | (1 << 6) | (k << 14),
            26 | (1 << 6),
            22 | ((131071 + 2 + start) << 14),
            11 | (1 << 6) | ((256 + k + 1) << 14) | (1 << 23),
            28 | (1 << 6) | (1 << 14) | (2 << 23),
        ]
        if start:
            ops.append(22 | ((131071 + 3) << 14))
        extra = b"".join(struct.pack("<BI", 4, len(s) + 1) + s + b"\0"
                         for s in (b"RacingTutorial", method))
        count = struct.pack("<I", n + len(ops))
        at = 4 * pc
        line = bytes(body[lines + at:lines + at + 4])
        parts.extend((
            body[:16], count, body[20:20 + at], struct.pack(f"<{len(ops)}I", *ops),
            body[20 + at:pool], struct.pack("<I", k + 2), body[pool + 4:lines - 8],
            extra, bytes(4), count, body[lines:lines + at], line * len(ops),
            body[lines + at:scopes], body[scopes:-8], struct.pack("<I", n + len(ops) - 1),
            body[-4:],
        ))
    return b"".join(parts)


def _queue_and_dock_ui(chunk: bytes) -> bytes:
    """Mirror Lobby and MinigameStartScreen in lua_probe_overlay on stock Windows Lua 5.1."""
    # Splice in file order, preserving nested calendar callbacks and debug records.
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
            raise ValueError(f"Unexpected Lua layout at lines {header[:2]}")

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

    # Lobby.QueuesUpdated: a visible crew page only needs the current row's
    # two changing options. Never reselect the game or reset the invite slots.
    splice((508, 511, 0, 1, 0, 5, 10), 7, 118, 4, 0, 0, 509, 18,
           (b"isShown", b"matchmaking", b"paneTop", b"paneBottom", b"myMode", 6, b"DsTable",
            b"Find", b"queuesDS", b"currentQueueID", b"selectedGame", b"tostring", 0,
            b"GetRowCount", 1, b"GetData", 16, b"string", b"gsub", b"Ui", b"GetString",
            b"InQueue", b"@1 ", b"", b"Invoke", b"setGameOption", 2, 15, 3, b"AvgWait", b"0", b"-"),
           """46c04100 5a000000 16000280 46004200 5a000000 16400180 46404200 5a000000 16800080 46804200
              5a400000 16000080 1e008000 46c04200 1700c300 16c01280 45400300 4680c300 86c04300 5c800001
              5a000000 16001180 86004400 9a000000 16401080 86404400 c5800400 06014400 dc800001 17c00001
              16c00e80 81c00400 cb00c500 dc800001 cd40c501 01410500 a0000d80 85810400 cb81c500 40028002
              81c20400 dc010002 9c810000 c6414400 17c00103 16c00a80 85810400 cb81c500 40028002 81c20500
              dc010002 9c810000 c5010600 c641c603 05820600 06c24604 41020700 1c820001 41420700 81820700
              c1420500 dc818002 06824200 0bc24704 81020800 c1420800 00038003 45830400 8b83c500 00048002
              41840800 9c030002 5c030000 1c420000 06824200 0bc24704 81020800 c1c20800 05830600 06c34606
              41030900 1c830001 17404903 16800080 41830900 5a430000 16000080 40030003 1c420003 1e008000
              9f40f27f 1e008000""")
    # Lobby.JoinQueueMulti: stats may already have arrived while choosing a mode.
    splice((636, 654, 0, 1, 0, 6, 71), 31, 544, 4, 70, 70, 653, 6,
           (b"QueuesUpdated",), "4bc04700 5c400001")

    # Show: only a new, live, non-lobby Pirate map may arm this card.
    splice((43, 136, 0, 2, 0, 11, 194), 77, 1298, 121, 27, 27, 58, 11,
           (b"dockOfferId", None, b"IsInLobby", b"pcall", 13, b"GetMinigameId", 1032, 1033, 1034),
           "0980d3a6 85000900 86c05301 9c808000 9a400000 16000580 85001400 c6804f00 "
           "00010000 9cc08001 9a000000 16800380 1740d401 16000380 05011400 46815400 "
           "80010000 1cc18001 1a010000 16800180 57c0d402 16c00080 5700d502 16400080 "
           "1740d502 16000080 094081a6")
    # Hide: disarm before re-entry. On teardown, release a tooltip directly
    # above the card so the stock Pop removes the card, not the tooltip.
    splice((150, 256, 0, 3, 0, 7, 206), 65, 1106, 104, 0, 0, 152, 9,
           (b"dockOfferId", b"Client", b"ContextDepth", b"IsCurrent", b"ToolTipHandler:InvokeHideToolTip",
            b"mList", b"Name", b"ToolTipInvoker", b"tooltipData", b"hashKey", b"TooltipMethods"),
           "c5c00000 c900d0a0 0601c101 1a010000 16400980 05811000 06c15002 18008188 "
           "16400880 05810500 0b015102 81411100 1c818001 1a010000 16c00680 05810500 "
           "06815102 45811000 46c1d002 4d41c402 06410102 06c15102 4681ce01 17400102 "
           "16400480 05410100 40018000 1c810001 45011200 4641d202 4681d202 57804102 "
           "16400280 57404402 16c00180 57404c02 16400180 5700d002 16c00080 85c11200 "
           "8b014803 00028002 9c418001")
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


def _start_screen_methods(stock: bytes):
    """Isolated successors of the two dock callbacks, never replacements for stock."""
    if hashlib.sha256(stock).hexdigest() != SOURCE:
        raise ValueError("Expected original Windows UI/ScriptsBase.bin")
    # Use the actual roster/dock owner to construct the predecessor, including
    # both queue methods and the reward listener. Only Show and Hide may change.
    group = _queue_and_dock_ui(b"".join(stock[a:b] for a, b in (
        (1920202, 1920453), (1926041, 1927206), (2324873, 2327959),
        (2328276, 2331215), (2346590, 2346900),
    )))
    show = group.index(struct.pack("<III4BI", 0, 43, 136, 0, 2, 0, 11, 221))
    hide = group.index(struct.pack("<III4BI", 0, 150, 256, 0, 3, 0, 9, 249), show)
    rewards = group.index(struct.pack("<III4B", 0, 652, 658, 0, 1, 0, 11), hide)

    def call(reg, key):
        # GETGLOBAL, SELF, CALL; no parameters except the receiver, no result.
        return struct.pack("<III", 5 | (reg << 6) | (key << 14),
                           11 | (reg << 6) | ((257 + key) << 14) | (reg << 23),
                           28 | (reg << 6) | (1 << 14) | (2 << 23))

    def constants(*names):
        return b"".join(struct.pack("<BI", 4, len(s) + 1) + s + b"\0" for s in names)

    old = group[show:hide]
    # Old PC26 is the first fresh offer, before the PC27 dock insertion.
    # Both ordinary and marketplace paths reach the original PC106 window Show.
    first = 20 + 26 * 4
    front = 20 + (107 + 27) * 4
    pool = 20 + 221 * 4
    child = old.index(stock[2326971:2327088], pool) - 4
    lines = child + 121 + 4
    scopes = lines + 221 * 4
    if (struct.unpack_from("<I", old, pool)[0] != 86
            or struct.unpack_from("<I", old, lines - 4)[0] != 221
            or struct.unpack_from("<I", old, 20 + 21 * 4)[0] != 0x80140016 + (27 << 14)):
        raise ValueError("Unexpected dock Show layout")
    locals_ = bytearray(old[scopes:])
    pos = 4
    for _ in range(struct.unpack_from("<I", locals_)[0]):
        pos += 4 + struct.unpack_from("<I", locals_, pos)[0]
        start, end = struct.unpack_from("<II", locals_, pos)
        # self and mode remain live at entry; the other three start after both calls.
        struct.pack_into("<II", locals_, pos, start + 6 if start else 0, end + 6)
        pos += 8
    # PC21 jumps over only the first call. PC24 targets the call itself;
    # the calendar closure and the branch from PC97 to the common path stay intact.
    count = struct.pack("<I", 227)
    jump = 20 + 21 * 4
    a, b = lines + first - 20, lines + front - 20
    new_show = b"".join((
        old[:16], count, old[20:jump], struct.pack("<I", 0x80140016 + (30 << 14)),
        old[jump + 4:first], call(2, 86), old[first:front], call(2, 88), old[front:pool],
        struct.pack("<I", 90), old[pool + 4:child],
        constants(b"RacingTutorial", b"NewOffer", b"NotificationHandler", b"PrioritizeOffer"),
        old[child:lines - 4], count, old[lines:a], old[a:a + 4] * 3, old[a:b],
        old[b - 4:b] * 3, old[b:scopes], locals_,
    ))
    changes = [(b"Show", old, new_show)]

    # Leave the entire tooltip/disarm prefix, the ordinary cancellation path,
    # the calendar closure and all jumps untouched. Replace the three Go words.
    old = group[hide:rewards]
    go = 20 + (104 + 43) * 4
    pool = 20 + 249 * 4
    child = old.index(stock[2330230:2330330], pool) - 4
    if (struct.unpack_from("<I", old, pool)[0] != 76
            or old[go:go + 12] != stock[2328712:2328724]):
        raise ValueError("Unexpected dock Hide layout")
    new_hide = b"".join((old[:go], call(3, 76), old[go + 12:pool], struct.pack("<I", 78),
                         old[pool + 4:child], constants(b"RacingTutorial", b"StartPending"), old[child:]))
    changes.append((b"Hide", old, new_hide))
    return changes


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


def _lobby_bytes(chunk: bytes) -> bytes:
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
    chunk = _queue_and_dock_ui(_communicator_claims(chunk))
    return stable_frame_updates(flash_sound_commands(defer_arena_map(chunk)))


def _splice_once(data, replacements):
    """All positions refer to the same predecessor. Never cascade into new bytes."""
    spans = []
    for old, new in replacements:
        at = data.index(old)
        if data.find(old, at + 1) != -1:
            raise ValueError("Ambiguous Windows Lua callback")
        spans.append((at, at + len(old), new))
    view = memoryview(data)
    cursor = 0
    parts = []
    for start, end, body in sorted(spans):
        if start < cursor:
            raise ValueError("Overlapping Windows Lua callbacks")
        parts.extend((view[cursor:start], body))
        cursor = end
    parts.append(view[cursor:])
    return b"".join(parts)


def _require_roster_pair(normal, probe):
    if (hashlib.sha256(normal).hexdigest() != "91e972fda5f7ef87eff3564645cd3cca36d470fa3c7b2ebf364dda6f64d26f52"
            or hashlib.sha256(probe).hexdigest() != "a52a41f7caaacee622c371e38f08efb69ab688961b0701bec0abb62d7dad469e"):
        raise ValueError("Expected the original private roster pair")


def _require_candidate_pair(normal, probe):
    if (hashlib.sha256(normal).hexdigest() != "396b6429c901858a19b2e08ea23297a077e0edd9565a6b16d997a91419f899d6"
            or hashlib.sha256(probe).hexdigest() != "34af1c5e178050e62255c92ac242be4f73ef5226d41a3c4fcfd70c770b9cf9c7"):
        raise ValueError("Expected the verified private minigame pair")


def _private_pair(stock, source, bridge, ui, overlay, lua):
    """Offline comparison only. Neither the CLI nor the client probe selects this pair."""
    if hashlib.sha256(source).hexdigest() != ui.SOURCE:
        raise ValueError("Expected the original private probe")
    normal = _lobby_bytes(stock)
    previous = overlay.compose_probe_source(overlay._client_fixes(source, True), bridge)
    _require_roster_pair(normal, previous)
    del previous

    methods, text = _minigame_methods(stock, source, ui, lua)
    edits = [(old, new) for owner, _, old, new in methods
             if owner not in (b"NotificationHandler", b"RacingTutorial")]
    # Install the helpers before SETGLOBAL. Resolve owned method offsets in
    # the augmented parent, never inside a newly inserted callback.
    for owner, start, end in ((b"NotificationHandler", 515265, 545005),
                              (b"RacingTutorial", 2043678, 2055014)):
        original = stock[start:end]
        ready = _publish_helpers(original, ui, lua)
        replacements = ((old, new) for table, _, old, new in methods if table == owner)
        edits.append((original, _splice_once(ready, replacements)))
    early = stock[1767779:1772341]
    edits.append((early, _guard_racing_handlers(early)))
    edits.extend((old, new) for _, old, new in _start_screen_methods(stock))
    candidate = _splice_once(normal, edits)
    probe = overlay.compose_probe_source(overlay._client_fixes(text, True), bridge)
    _require_candidate_pair(candidate, probe)
    return candidate, probe, edits


def build(source: Path, output: Path) -> None:
    chunk = _lobby_bytes(source.read_bytes())
    with output.open("xb") as dest:
        dest.write(chunk)


if __name__ == "__main__":
    build(Path(sys.argv[1]), Path(sys.argv[2]))
