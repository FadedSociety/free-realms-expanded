"""The Lua JSON bridge and its Python driver speak one file protocol.

The bridge itself is Lua; the harness runs the real bridge in a real Lua 5.1
interpreter when one is available (set LUA to its path) and skips otherwise.
The Python driver always runs.
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import shutil
import struct
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LAB = ROOT.parent / "lab"
SCRIPT = ROOT / "scripts" / "lua_bridge.py"
BRIDGE_LUA = ROOT / "scripts" / "lua_bridge.lua"
STUB = ROOT / "tests" / "fixtures" / "lua_bridge_stub.lua"


def load_script(name: str):
    spec = importlib.util.spec_from_file_location(name.replace(".py", ""), ROOT / "scripts" / name)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


lua_bridge = load_script("lua_bridge.py")
lua_probe_overlay = load_script("lua_probe_overlay.py")


def find_lua() -> str | None:
    for name in (os.environ.get("LUA"), "lua", "lua51", "lua5.1"):
        found = shutil.which(name) if name else None
        if not found:
            continue
        try:
            version = subprocess.run([found, "-v"], capture_output=True, text=True,
                                     timeout=5)
        except (OSError, subprocess.SubprocessError):
            continue
        if "Lua 5.1" in (version.stdout + version.stderr):
            return found
    return None


LUA = find_lua()


class BridgeClientTests(unittest.TestCase):
    """The Python side: ids, partial result lines, timeouts and row selection."""

    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="osfr-lua-bridge-"))
        self.run = self.temp / "run"
        (self.run / "client").mkdir(parents=True)
        self.bridge = lua_bridge.Bridge(self.run, timeout=0.2, poll=0.01)

    def tearDown(self):
        self.bridge.close()
        shutil.rmtree(self.temp)

    def test_ids_are_unique_and_results_are_matched_by_id(self):
        first = self.bridge.send("state")
        second = self.bridge.send("click", target="dialog", text="Talk")
        self.assertNotEqual(first, second)
        results = self.run / lua_bridge.RESULTS
        results.write_text(
            json.dumps({"id": "another-client", "ok": True}) + "\n"
            + json.dumps({"id": first, "ok": True, "cmd": "state"}) + "\n",
            encoding="utf-8")
        self.assertEqual(self.bridge.wait(first, timeout=1)["cmd"], "state")
        with self.assertRaises(lua_bridge.BridgeError):
            self.bridge.wait(second, timeout=0.05)

    def test_a_partial_result_line_is_completed_on_the_next_read(self):
        request = self.bridge.send("state")
        results = self.run / lua_bridge.RESULTS
        whole = json.dumps({"id": request, "ok": True, "cmd": "state"})
        results.write_text(whole[:12], encoding="utf-8")
        with self.assertRaises(lua_bridge.BridgeError):
            self.bridge.wait(request, timeout=0.05)
        with results.open("a", encoding="utf-8") as handle:
            handle.write(whole[12:] + "\n")
        self.assertTrue(self.bridge.wait(request, timeout=1)["ok"])

    def test_an_unanswered_request_names_the_run_results_file(self):
        with self.assertRaisesRegex(lua_bridge.BridgeError, "lua-bridge-state.jsonl"):
            self.bridge.state()

    def test_the_bridge_owns_its_protocol_fields(self):
        with self.assertRaises(ValueError):
            self.bridge.send("state", id="forced")
        with self.assertRaises(ValueError):
            self.bridge.click("dialog")
        with self.assertRaises(ValueError):
            self.bridge.click("dialog", text="Talk", index=0)
        with self.assertRaises(ValueError):
            self.bridge.chat("")
        self.assertTrue((self.run / lua_bridge.COMMANDS).is_file())

    def test_dialog_rows_are_selected_by_name_or_first_page(self):
        rows = [{"text": "Goodbye"}, {"text": "Cooking: Strong Arm Stew"},
                {"text": "Harvesting"}]
        self.assertEqual(lua_bridge.find_label(rows, "GOODBYE")["text"], "Goodbye")
        self.assertEqual(lua_bridge.find_label(rows, "cooking")["text"],
                         "Cooking: Strong Arm Stew")
        self.assertEqual(lua_bridge.choose_page(rows)["text"], "Cooking: Strong Arm Stew")
        with self.assertRaisesRegex(lua_bridge.BridgeError, "ambiguous"):
            lua_bridge.find_label([{"text": "Talk to A"}, {"text": "Talk to B"}], "Talk")
        with self.assertRaisesRegex(lua_bridge.BridgeError, "not offered"):
            lua_bridge.find_label(rows, "Nope")
        with self.assertRaisesRegex(lua_bridge.BridgeError, "no page"):
            lua_bridge.choose_page([{"text": "Goodbye"}])


@unittest.skipUnless(LUA, "set LUA to a Lua 5.1 interpreter to run the bridge stub")
class LuaBridgeTests(unittest.TestCase):
    """The real bridge, driven through OnUpdate in a stub client."""

    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="osfr-lua-bridge-lua-"))
        self.run = self.temp / "run"
        (self.run / "client").mkdir(parents=True)
        self.bridge = lua_bridge.Bridge(self.run, timeout=2)
        self.lua = LUA

    def tearDown(self):
        self.bridge.close()
        shutil.rmtree(self.temp)

    def _send(self, requests):
        return [self.bridge.send(cmd, **fields) for cmd, fields in requests]

    def _tick(self, scenario):
        result = subprocess.run(
            [self.lua, str(STUB), scenario, str(BRIDGE_LUA)],
            cwd=self.run / "client", capture_output=True, text=True, encoding="utf-8",
            errors="replace", timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        return [line for line in result.stdout.splitlines() if line]

    def _answers(self, ids):
        return [self.bridge.wait(request, timeout=2) for request in ids]

    def _result_lines(self):
        path = self.run / lua_bridge.RESULTS
        return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()
                if line.strip()]

    def test_state_reports_zone_position_target_and_windows(self):
        [request] = self._send([("state", {})])
        self.assertEqual(self._tick("base"), [])
        [state] = self._answers([request])
        self.assertTrue(state["ok"])
        self.assertEqual(state["zone"], "Cobblestone")
        self.assertEqual(state["position"], [120.5, 3.25, -44.75])
        self.assertEqual(state["closest"], "Samantha")
        self.assertEqual(state["navigation"], {
            "atlas": False, "hotkeys": True, "minigame": False,
            "IsInCombat": False, "IsInInstance": True,
        })
        self.assertIn("Main.wndInventory", state["windows"])
        self.assertNotIn("dialog", state)

    def test_start_card_identifies_the_visible_offer_not_a_stale_row(self):
        [request] = self._send([("state", {})])
        self.assertEqual(self._tick("offer"), [])
        [visible] = self._answers([request])
        self.assertEqual(visible["offer"], {
            "name": "Petty Yetis!", "icon": 316, "difficulty": 2,
            "gameType": 4, "profileType": 2, "gameId": 13035,
        })
        [request] = self._send([("state", {})])
        self.assertEqual(self._tick("closedOffer"), [])
        [closed] = self._answers([request])
        self.assertNotIn("offer", closed)

    def test_merchant_distinguishes_blank_and_missing_text_and_reads_the_last_page(self):
        ids = self._send([("merchant", {}), ("merchant", {"offset": 32}),
                          ("merchant", {"offset": -1}), ("merchant", {"offset": 34})])
        self.assertEqual(self._tick("merchant"), [])
        first, last, negative, beyond = self._answers(ids)
        self.assertEqual(first["total"], 33)
        self.assertEqual(first["nextOffset"], 32)
        self.assertEqual([r["index"] for r in first["rows"]], list(range(32)))
        self.assertEqual(first["rows"][0]["description"], "")
        self.assertEqual(first["rows"][0]["descriptionType"], "string")
        self.assertEqual(first["rows"][1]["descriptionType"], "nil")
        self.assertNotIn("nextOffset", last)
        self.assertEqual(last["rows"], [{
            "index": 32, "item": 2532, "icon": 95, "name": "Recipe",
            "description": "Make a hammer.", "descriptionType": "string",
            "price": 75, "memberPrice": 60, "membersOnly": 0,
        }])
        for result in (negative, beyond):
            self.assertFalse(result["ok"])
            self.assertIn("offset", result["error"])

    def test_merchant_does_not_report_cached_stock_on_the_sell_tab(self):
        [request] = self._send([("merchant", {})])
        self.assertEqual(self._tick("selling"), [])
        [result] = self._answers([request])
        self.assertFalse(result["ok"])
        self.assertIn("Buy tab", result["error"])
        self.assertNotIn("rows", result)

    def test_dialog_rows_and_named_clicks_use_the_client_paths(self):
        requests = [
            ("state", {}),
            ("click", {"target": "dialog", "text": "cook"}),
            ("click", {"target": "dialog", "index": 2}),
            ("click", {"target": "dialog", "text": "nope"}),
            ("click", {"target": "radial", "text": "Talk"}),
            ("key", {"key": "E"}),
        ]
        ids = self._send(requests)
        self.assertEqual(self._tick("dialog"), ["dialog\t0", "dialog\t2"])
        state, first, second, missing, no_menu, key = self._answers(ids)
        self.assertEqual(state["dialog"]["text"], "Samantha greets you.")
        self.assertEqual([row["text"] for row in state["dialog"]["rows"]],
                         ["Cooking: Strong Arm Stew", "Harvesting", "Goodbye"])
        self.assertEqual((first["ok"], first["index"], first["text"]), (True, 0,
                         "Cooking: Strong Arm Stew"))
        self.assertEqual((second["ok"], second["index"]), (True, 2))
        self.assertIn("no dialog row matches", missing["error"])
        self.assertIn("radial menu is not shown", no_menu["error"])
        self.assertIn("unsupported", key["error"])

    def test_radial_and_housing_clicks_send_their_event_ids(self):
        ids = self._send([
            ("state", {}),
            ("click", {"target": "radial", "text": "talk"}),
            ("click", {"target": "radial", "text": "nope"}),
        ])
        self.assertEqual(self._tick("radial"), ["radial\t7"])
        state, clicked, refused = self._answers(ids)
        self.assertEqual(state["radial"]["buttons"],
                         [{"index": 0, "text": "Talk", "event": 7},
                          {"index": 1, "text": "Barter", "event": 8}])
        self.assertEqual((clicked["ok"], clicked["event"]), (True, 7))
        self.assertFalse(refused["ok"])

        # A fresh run for the housing radial: its click calls Housing, not Ui.
        self.bridge.close()
        shutil.rmtree(self.run)
        (self.run / "client").mkdir(parents=True)
        self.bridge = lua_bridge.Bridge(self.run, timeout=2)
        ids = self._send([("click", {"target": "housing", "text": "up"})])
        self.assertEqual(self._tick("housing"), ["housing\t1001"])
        [clicked] = self._answers(ids)
        self.assertEqual((clicked["ok"], clicked["event"]), (True, 1001))

    def test_refused_commands_run_no_client_action(self):
        ids = self._send([
            ("wat", {}),
            ("key", {"key": "E"}),
            ("move", {"x": 1}),
            ("click", {"target": "dialog", "text": "Talk"}),
            ("chat", {}),
        ])
        with (self.run / lua_bridge.COMMANDS).open("a", encoding="utf-8", newline="\n") as handle:
            handle.write("not json\n")
        self.assertEqual(self._tick("base"), [])
        for answer in self._answers(ids):
            self.assertFalse(answer["ok"], answer)
        self.assertTrue(all("error" in answer for answer in self._answers(ids)))
        self.assertIn("invalid json", self._result_lines()[-1]["error"])

    def test_utf8_text_and_json_escapes_round_trip(self):
        [request] = self._send([("chat", {"text": "caf\u00e9"})])
        with (self.run / lua_bridge.COMMANDS).open("a", encoding="utf-8", newline="\n") as handle:
            handle.write('{"id":"escape-1","cmd":"chat","text":"caf\\u00e9"}\n')
        self.assertEqual(self._tick("base"), ["chat\tcaf\u00e9", "chat\tcaf\u00e9"])
        self.assertEqual(self._answers([request])[0]["text"], "caf\u00e9")
        self.assertEqual(self.bridge.wait("escape-1", timeout=2)["text"], "caf\u00e9")

    def test_a_partial_command_line_is_read_once(self):
        (self.run / lua_bridge.COMMANDS).write_text(
            '{"id":"partial-1","cmd":"state"}', encoding="utf-8")
        self.assertEqual(self._tick("partial"), [])
        answer = self.bridge.wait("partial-1", timeout=2)
        self.assertTrue(answer["ok"])
        self.assertEqual(answer["cmd"], "state")

    def test_a_reload_does_not_repeat_an_answered_command(self):
        [request] = self._send([("click", {"target": "dialog", "text": "Goodbye"})])
        self.assertEqual(self._tick("dialog"), ["dialog\t2"])
        [answer] = self._answers([request])
        self.assertTrue(answer["ok"])
        self.assertEqual(self._tick("dialog"), [])
        self.assertEqual(sum(1 for line in self._result_lines() if line.get("id") == request), 1)

    def test_a_closed_dialog_keeps_the_last_body_for_the_driver(self):
        state_id, click_id = self._send([
            ("state", {}),
            ("click", {"target": "dialog", "text": "Goodbye"}),
        ])
        self.assertEqual(self._tick("closed"), [])
        state, refused = self._answers([state_id, click_id])
        self.assertFalse(state["dialog"]["shown"])
        self.assertEqual(state["dialog"]["text"], "The page body.")
        self.assertEqual(state["dialog"]["rows"], [{"index": 0, "text": "Goodbye"}])
        self.assertFalse(refused["ok"])
        self.assertIn("no dialog is shown", refused["error"])


class _FakeClient(threading.Thread):
    """File-protocol stand-in for a logged-in client, for the demo sequence only."""

    def __init__(self, run):
        super().__init__(daemon=True)
        self.run_dir = run
        self.stopping = threading.Event()
        self.processed = 0
        self.closest = ""
        self.radial: list[dict] = []
        self.dialog: dict | None = None
        self.chats: list[str] = []
        self.interactions = 0

    def stop(self):
        self.stopping.set()

    def _answer(self, request, **fields):
        record = {"id": request["id"], "cmd": request.get("cmd"), "ok": True}
        record.update(fields)
        with (self.run_dir / lua_bridge.RESULTS).open("a", encoding="utf-8", newline="\n") as out:
            out.write(json.dumps(record) + "\n")

    def _state(self):
        state = {"zone": "Cobblestone", "position": [0, 0, 0]}
        if self.closest:
            state["closest"] = self.closest
        if self.radial:
            state["radial"] = {"shown": True, "buttons": self.radial}
        if self.dialog:
            state["dialog"] = {"shown": True, **self.dialog}
        return state

    def _handle(self, request):
        cmd = request.get("cmd")
        if cmd == "state":
            self._answer(request, **self._state())
        elif cmd == "chat":
            self.chats.append(request.get("text"))
            if "realm goto samantha" in request.get("text", ""):
                self.closest = "Samantha"
            self._answer(request, text=request.get("text"))
        elif cmd == "interact":
            self.interactions += 1
            self.radial = [{"index": 0, "text": "Talk", "event": 7}]
            self._answer(request)
        elif cmd == "click" and request.get("target") == "radial" and self.radial:
            self.radial = []
            self.dialog = {"text": "Samantha greets you.", "rows": [
                {"index": 0, "text": "Cooking: Strong Arm Stew"},
                {"index": 1, "text": "Goodbye"}]}
            self._answer(request, target="radial", text="Talk", event=7)
        elif cmd == "click" and request.get("target") == "dialog" and self.dialog:
            self.dialog = {"text": "Stew page.", "rows": self.dialog["rows"]}
            self._answer(request, target="dialog", index=0, text=request.get("text"))
        else:
            with (self.run_dir / lua_bridge.RESULTS).open("a", encoding="utf-8",
                                                          newline="\n") as out:
                out.write(json.dumps({"id": request.get("id"), "ok": False,
                                      "error": "unexpected"}) + "\n")

    def run(self):
        commands = self.run_dir / lua_bridge.COMMANDS
        while not self.stopping.is_set():
            try:
                lines = commands.read_text(encoding="utf-8").splitlines()
            except FileNotFoundError:
                lines = []
            for line in lines[self.processed:]:
                self.processed += 1
                try:
                    record = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if isinstance(record, dict):
                    self._handle(record)
            time.sleep(0.01)


class DemoTests(unittest.TestCase):
    """The recorded demo sequence over the real file protocol (client stand-in)."""

    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="osfr-lua-bridge-demo-"))
        self.run = self.temp / "run"
        (self.run / "client").mkdir(parents=True)
        self.fake = _FakeClient(self.run)
        self.fake.start()

    def tearDown(self):
        self.fake.stop()
        self.fake.join(timeout=2)
        shutil.rmtree(self.temp)

    def test_demo_gotos_talks_clicks_a_page_and_reads_the_body(self):
        transcript = lua_bridge.demo(self.run, wait=2, bridge_timeout=2)
        self.assertEqual([step["step"] for step in transcript],
                         ["state.initial", "state.world", "chat.goto", "state.near",
                          "interact", "state.menu", "click.talk", "state.dialog",
                          "click.page", "state.page"])
        self.assertEqual(self.fake.chats, ["realm goto samantha"])
        self.assertEqual(self.fake.interactions, 1)
        self.assertEqual(transcript[6]["request"],
                         {"cmd": "click", "target": "radial", "text": "Talk"})
        self.assertEqual(transcript[8]["request"]["text"], "Cooking: Strong Arm Stew")
        self.assertEqual(transcript[-1]["result"]["dialog"]["text"], "Stew page.")
        recorded = (self.run / lua_bridge.DEMO).read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(recorded), len(transcript))
        self.assertEqual(json.loads(recorded[-1])["result"]["dialog"]["text"], "Stew page.")


class ProbeCompositionTests(unittest.TestCase):
    """The disposable copy includes the startup chat repair and the repository bridge."""

    def _paired_source(self):
        if not (LUA and (LAB / "content/lua-probe/lua-probe.json").is_file()
                and (LAB / "working/OSFR.Client/OSFR Client/UI/ScriptsBase.bin").is_file()):
            self.skipTest("requires Lua 5.1 and the private client probe")
        client = LAB / "working/OSFR.Client/OSFR Client"
        with tempfile.TemporaryDirectory() as folder:
            built = Path(folder) / lua_probe_overlay.BASE
            built.parent.mkdir()
            load_script("lobby_ui.py").build(client / lua_probe_overlay.BASE, built)
            return lua_probe_overlay.validate_lua_probe(
                LAB / "content/lua-probe", folder, LAB)["run_source"]

    def _run_minigame_ui(self, tables, fixture):
        source = LAB / "content/lua-probe/ScriptsBase.bin"
        if not (LUA and source.is_file()):
            self.skipTest("requires Lua 5.1 and the private client probe")
        patched = load_script("minigame_ui.py").patch(source.read_bytes())
        parts = []
        for name in tables:
            start = patched.rindex(b"  " + name + b" = {")
            parts.append(patched[start:patched.index(b"\n  }", start) + 4])
        harness = (b"function loadUI()\n" + b"\n".join(parts) + b"\nend\n"
                   + (ROOT / "tests/fixtures" / fixture).read_bytes())
        result = subprocess.run([LUA, "-"], input=harness, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_garage_keeps_available_vehicle_tabs_after_resize_and_reveal(self):
        self._run_minigame_ui((b"NavigationHandler", b"VehicleGarage", b"VehicleBrowser"),
                              "garage_navigation.lua")

    def test_zone_animation_finishes_independently_of_the_minigame_offer(self):
        self._run_minigame_ui((b"NotificationHandler", b"Lobby", b"MinigameDetail",
                               b"RacingTutorial", b"MinigameStartScreen"), "arrival_priority.lua")

    def test_race_go_requires_an_explicit_tutorial_close(self):
        self._run_minigame_ui((b"Delegate", b"TutorialDialog", b"RacingTutorial", b"MiniGameHandler",
                               b"MinigameStartScreen", b"NotificationHandler"), "racing_lesson.lua")

    def test_early_offer_guards_recover_the_exact_windows_callbacks(self):
        original = LAB / "working/OSFR.Client/OSFR Client" / lua_probe_overlay.BASE
        if not original.is_file():
            self.skipTest("requires original Windows Lua 5.1 client")
        with original.open("rb") as client:
            client.seek(1767779)
            stock = client.read(4562)
        guard = load_script("lobby_ui.py")._guard_racing_handlers
        patched = guard(stock)
        for unexpected in (patched, stock[:-1], stock[:-1] + b"\x01"):
            with self.assertRaises(ValueError):
                guard(unexpected)

        # Invert only the added instructions, their debug lines and two constants.
        # Compare the whole result, including branch offsets and all original scopes.
        restored = bytearray()
        for pc, added, original_count, original_keys, method in (
            (11, 5, 84, 38, b"CancelLesson"),
            (18, 5, 68, 33, b"CancelLesson"),
            (11, 6, 15, 10, b"StartPending"),
            (0, 5, 110, 47, b"NewOffer"),
        ):
            count = struct.unpack_from("<I", patched, 16)[0]
            self.assertEqual(count, original_count + added)
            pool = 20 + 4 * count
            self.assertEqual(struct.unpack_from("<I", patched, pool)[0], original_keys + 2)
            extra = patched.index(b"\x04\x0f\0\0\0RacingTutorial\0", pool)
            children = patched.index(method + b"\0", extra) + len(method) + 1
            self.assertEqual(struct.unpack_from("<II", patched, children), (0, count))
            lines = children + 8
            end = lines + 4 * count + 25
            self.assertEqual(struct.unpack_from("<II", patched, end - 8), (count - 1, 0))
            restored.extend(patched[:16] + struct.pack("<I", original_count))
            restored.extend(patched[20:20 + pc * 4] + patched[20 + (pc + added) * 4:pool])
            restored.extend(struct.pack("<I", original_keys) + patched[pool + 4:extra])
            restored.extend(struct.pack("<II", 0, original_count))
            restored.extend(patched[lines:lines + pc * 4] + patched[lines + (pc + added) * 4:end - 8])
            restored.extend(struct.pack("<II", original_count - 1, 0))
            patched = patched[end:]
        self.assertFalse(patched)
        self.assertEqual(restored, stock)

    def test_helpers_are_ready_at_publication_without_replacing_events(self):
        original = LAB / "working/OSFR.Client/OSFR Client" / lua_probe_overlay.BASE
        if not original.is_file():
            self.skipTest("requires original Windows Lua 5.1 client")
        try:
            from lupa.lua51 import LuaRuntime
        except ImportError:
            self.skipTest("requires Lua 5.1 compiler binding")
        self._check_publication(original.read_bytes(), LuaRuntime(encoding=None),
                                load_script("lobby_ui.py"), load_script("minigame_ui.py"))

    def _check_publication(self, stock, lua, lobby, ui):
        self.assertEqual(hashlib.sha256(stock).hexdigest(), lobby.SOURCE)
        width = lua.eval(b"string.dump(function() end)")[8]
        compare = lua.eval(b"""function(original, patched, owner)
          local function install(chunk, expected)
            local published, names = nil, {}
            local env = {Client={}, Ui={GetName=function(name)
              names[#names+1] = name
              return name
            end}}
            setmetatable(env, {__newindex=function(t, key, value)
              if key == owner then
                assert(not published)
                published = value
                if owner == 'RacingTutorial' then
                  assert((value.lessonModes ~= nil) == expected)
                  if expected then
                    for i=277,282 do assert(value.lessonModes[i] == (i%2==1 and 1 or 2)) end
                    for _, field in ipairs({'PendingRow','NewOffer','CancelLesson','StartPending'}) do
                      assert(type(value[field]) == 'function')
                    end
                  end
                else
                  assert((type(value.PrioritizeOffer) == 'function') == expected)
                end
              end
              rawset(t, key, value)
            end})
            setfenv(chunk, env)()
            assert(published and published == env[owner])
            return env, table.concat(names, '|')
          end
          local before, oldNames = install(original, false)
          local after, newNames = install(patched, true)
          assert(oldNames == newNames)
          local function same(left, right)
            assert(type(left) == type(right))
            if type(left) == 'function' then
              assert(string.dump(left) == string.dump(right))
            elseif type(left) == 'table' then
              for k, v in pairs(left) do same(v, right[k]) end
            else
              assert(left == right)
            end
          end
          for k, v in pairs(before) do
            if k ~= 'Ui' then same(v, after[k]) end
          end
          for k in pairs(after) do assert(before[k] ~= nil) end
          return after[owner]
        end""")
        for start, stop, owner, pc, kids_at, kids, n in (
            (515265, 545005, b"NotificationHandler", 147, 2620, 51, 157),
            (2043678, 2055014, b"RacingTutorial", 96, 1566, 20, 98),
        ):
            old = stock[start:stop]
            new = lobby._publish_helpers(old, ui, lua)
            for stale in (new, old[:-1], old[:-1] + b"\x01"):
                with self.assertRaises(ValueError):
                    lobby._publish_helpers(stale, ui, lua)

            # Remove only the call, appended child and its three debug lines.
            code = 20 + struct.unpack_from("<I", old)[0]
            at = code + pc * 4
            self.assertEqual(struct.unpack_from("<I", new, code - 4)[0], n + 3)
            self.assertEqual(struct.unpack_from("<I", new, kids_at + 12)[0], kids + 1)
            lines = len(new) - 8 - 4 * (n + 3)
            self.assertEqual(struct.unpack_from("<I", new, lines - 4)[0], n + 3)
            restored = b"".join((
                new[:code - 4], struct.pack("<I", n), new[code:at], new[at + 12:kids_at + 12],
                struct.pack("<I", kids), new[kids_at + 16:len(old) - 4 * n],
                struct.pack("<I", n), new[lines:lines + pc * 4], new[lines + (pc + 3) * 4:],
            ))
            self.assertEqual(restored, old)

            def load(module):
                chunk = stock[:12] + module
                converted = lobby._lua51_width(chunk, width)
                self.assertEqual(lobby._lua51_width(converted, 4), chunk)
                return lua.compile(converted)

            compare(load(old), load(new), owner)

    def test_private_windows_methods_preserve_deferred_zone_and_unowned_siblings(self):
        original = LAB / "working/OSFR.Client/OSFR Client" / lua_probe_overlay.BASE
        probe = LAB / "content/lua-probe/ScriptsBase.bin"
        if not original.is_file() or not probe.is_file():
            self.skipTest("requires original Windows client and probe")
        try:
            from lupa.lua51 import LuaRuntime
        except ImportError:
            self.skipTest("requires Lua 5.1 compiler binding")
        fixtures = {name: (ROOT / "tests/fixtures" / name).read_bytes() for name in
                    ("racing_lesson.lua", "garage_navigation.lua", "arrival_priority.lua")}
        self._check_methods(original.read_bytes(), probe.read_bytes(), LuaRuntime,
                            load_script("lobby_ui.py"), load_script("minigame_ui.py"), fixtures)

    def _check_methods(self, stock, source, runtime, lobby, ui, fixtures):
        lua = runtime(encoding=None)
        changes, text = lobby._minigame_methods(stock, source, ui, lua)
        for bad_stock, bad_probe in ((stock[:-1], source), (stock, text)):
            with self.assertRaises(ValueError):
                lobby._minigame_methods(bad_stock, bad_probe, ui, lua)
        width = lua.eval(b"string.dump(function() end)")[8]

        # Apply only inside the six approved parent spans. Include the initializer
        # where needed and prove the inverse recovers every unrelated child and export.
        for owner, start, stop, count in (
            (b"NotificationHandler", 515265, 545005, 3),
            (b"MinigameDetail", 1787325, 1796589, 1),
            (b"Lobby", 1902441, 1979287, 1),
            (b"RacingTutorial", 2043678, 2055014, 3),
            (b"VehicleGarage", 2145565, 2162659, 4),
            (b"TutorialDialog", 2609818, 2616860, 2),
        ):
            original = stock[start:stop]
            if owner in (b"NotificationHandler", b"RacingTutorial"):
                original = lobby._publish_helpers(original, ui, lua)
            methods = [(old, new) for table, _, old, new in changes if table == owner]
            self.assertEqual(len(methods), count)
            module = original
            for old, new in methods:
                self.assertEqual(module.count(old), 1)
                self.assertNotEqual(old, new)
                module = module.replace(old, new, 1)
                self.assertNotIn(old, module)
            chunk = stock[:12] + module
            host = lobby._lua51_width(chunk, width)
            self.assertEqual(lobby._lua51_width(host, 4), chunk)
            for old, new in reversed(methods):
                self.assertEqual(module.count(new), 1)
                module = module.replace(new, old, 1)
            self.assertEqual(module, original)

        # Run the isolated callbacks, not the parent modules. The surrounding
        # tables come from the probe, including the still-separate roster screen.
        for name, tables in (
            ("racing_lesson.lua", b"Delegate TutorialDialog RacingTutorial MiniGameHandler MinigameStartScreen NotificationHandler"),
            ("garage_navigation.lua", b"NavigationHandler VehicleGarage VehicleBrowser"),
            ("arrival_priority.lua", b"NotificationHandler Lobby MinigameDetail RacingTutorial MinigameStartScreen"),
        ):
            vm = runtime(encoding=None)
            parts = [b"local methods = ...\nfunction loadUI()"]
            bindings = vm.table()
            for owner in tables.split():
                pos = text.rindex(b"  " + owner + b" = {")
                parts.append(text[pos:text.index(b"\n  }", pos) + 4])
                for table, field, _, body in changes:
                    if table == owner:
                        key = table + b"." + field
                        bindings[key] = vm.compile(lobby._lua51_width(stock[:12] + body, width))
                        parts.append(key + b" = methods['" + key + b"']")
            parts.extend((b"end", fixtures[name]))
            vm.execute(b"\n".join(parts), bindings)
            if name == "arrival_priority.lua":
                vm.execute(b"""
                  local pending
                  FunctionStack = {Push=function(_, _, _, callback) pending=callback end}
                  NotificationHandler.m_suppressNotifications = true
                  NotificationHandler:LoadingZone(9)
                  local key, value = debug.getupvalue(pending, 1)
                  assert(key == 'zoneId' and value == 9)
                """)

    def test_invite_roster_reads_current_queue_on_entry_and_update(self):
        source = self._paired_source()
        lobby = source.index(b"  Lobby = {")

        def method(name, following):
            start = source.index(b"    " + name + b" = function(", lobby)
            return source[start:source.index(b"    " + following + b" = function(", start)]

        harness = (b"Lobby = {\n" + method(b"QueuesUpdated", b"QueuesPopulate")
                   + method(b"JoinQueueMulti", b"EnterQueue") + b"}\n"
                   + (ROOT / "tests/fixtures/queue_roster.lua").read_bytes())
        result = subprocess.run([LUA, "-"], input=harness, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)

    def _dock_methods(self, source):
        card = source.index(b"  MinigameStartScreen = {")

        def methods(first, following, owner=card):
            start = source.index(b"    " + first + b" = function(", owner)
            return source[start:source.index(b"    " + following + b" = function(", start)]

        return b"MinigameStartScreen = {\n" + b"".join((
            methods(b"Show", b"OnResize"), methods(b"Hide", b"OnMarketClosed"),
            methods(b"GetMinigameId", b"GetLeaderboardId"), methods(b"GetMinigameType", b"GetMinigameName"),
            methods(b"GetRewardsData", b"GetCurrentJobIcon"), methods(b"OnRewardsData", b"PopulateRewards"),
        )) + b"}\nToolTipHandler = {\n" + methods(
            b"InvokeShowToolTip", b"getDataArray", source.index(b"  ToolTipHandler = {")
        ) + b"}\nTooltipMethods = {\n" + methods(
            b"Hide", b"split", source.index(b"  TooltipMethods = {")
        ) + b"}\n"

    def test_only_a_lost_foreground_pirate_offer_releases_the_dock(self):
        harness = self._dock_methods(self._paired_source()) + (ROOT / "tests/fixtures/dock_offer.lua").read_bytes()
        result = subprocess.run([LUA, "-"], input=harness, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_lesson_and_arrival_keep_the_existing_dock_packet_sequence(self):
        original = LAB / "working/OSFR.Client/OSFR Client" / lua_probe_overlay.BASE
        probe = LAB / "content/lua-probe/ScriptsBase.bin"
        if not original.is_file() or not probe.is_file():
            self.skipTest("requires original Windows client and probe")
        try:
            from lupa.lua51 import LuaRuntime
        except ImportError:
            self.skipTest("requires Lua 5.1 compiler binding")
        fixtures = {name: (ROOT / "tests/fixtures" / name).read_bytes() for name in
                    ("racing_lesson.lua", "dock_offer.lua")}
        self._check_card(original.read_bytes(), probe.read_bytes(), LuaRuntime, load_script("lobby_ui.py"),
                         load_script("minigame_ui.py"), lua_probe_overlay, fixtures)

    def _check_card(self, stock, source, runtime, lobby, ui, overlay, fixtures):
        dock = overlay._dock_card_source(source)
        combined = overlay._dock_card_source(ui.patch(source))
        with self.assertRaises(ValueError):
            overlay._dock_card_source(combined)
        with self.assertRaises(ValueError):
            lobby._start_screen_methods(stock[:-1])
        changes = lobby._start_screen_methods(stock)
        self.assertEqual([key for key, _, _ in changes], [b"Show", b"Hide"])
        # Both variants must still contain the original calendar children.
        for (_, old, new), child in zip(changes, (stock[2326971:2327088], stock[2330230:2330330])):
            self.assertEqual(old.count(child), 1)
            self.assertEqual(new.count(child), 1)
        group = lobby._queue_and_dock_ui(b"".join(stock[a:b] for a, b in (
            (1920202, 1920453), (1926041, 1927206), (2324873, 2327959),
            (2328276, 2331215), (2346590, 2346900),
        )))
        current = group
        for _, old, new in changes:
            self.assertEqual(current.count(old), 1)
            current = current.replace(old, new, 1)
            self.assertNotIn(old, current)
        for _, old, new in reversed(changes):
            self.assertEqual(current.count(new), 1)
            current = current.replace(new, old, 1)
        self.assertEqual(current, group)

        for updated in (False, True):
            text = combined if updated else dock
            for windows in (False, True):
                for name in (("dock_offer.lua", "racing_lesson.lua") if updated else ("dock_offer.lua",)):
                    vm = runtime(encoding=None)
                    methods = vm.table()
                    parts = [b"local methods = ...\nfunction loadUI()"]
                    if updated:
                        tables = b"Delegate TutorialDialog RacingTutorial MiniGameHandler NotificationHandler"
                        if name == "racing_lesson.lua":
                            tables += b" MinigameStartScreen"
                        for owner in tables.split():
                            at = text.rindex(b"  " + owner + b" = {")
                            parts.append(text[at:text.index(b"\n  }", at) + 4])
                    if name == "dock_offer.lua":
                        parts.append(self._dock_methods(text))
                    if windows:
                        width = vm.eval(b"string.dump(function() end)")[8]
                        for key, old, new in changes:
                            body = new if updated else old
                            chunk = stock[:12] + body
                            host = lobby._lua51_width(chunk, width)
                            self.assertEqual(lobby._lua51_width(host, 4), chunk)
                            methods[key] = vm.compile(host)
                            parts.append(b"MinigameStartScreen." + key + b" = methods." + key)
                    parts.append(b"end")
                    if name == "dock_offer.lua":
                        parts.append(b"Ui={GetName=tostring}; Client={}; loadUI()")
                        if updated:
                            parts.append(b"Delegate:AddSupportToClassObject(TutorialDialog, 'TutorialDialog')")
                    parts.append(fixtures[name])
                    vm.execute(b"\n".join(parts), methods)

    def test_private_pair_is_reversible_and_not_a_roster_input(self):
        original = LAB / "working/OSFR.Client/OSFR Client" / lua_probe_overlay.BASE
        probe = LAB / "content/lua-probe/ScriptsBase.bin"
        if not original.is_file() or not probe.is_file():
            self.skipTest("requires original Windows client and probe")
        try:
            from lupa.lua51 import LuaRuntime
        except ImportError:
            self.skipTest("requires Lua 5.1 compiler binding")
        scratch = Path(tempfile.mkdtemp(prefix="osfr-pair-check-")).resolve()
        self._check_pair(original.read_bytes(), probe.read_bytes(), BRIDGE_LUA.read_bytes(),
                         LuaRuntime(encoding=None), load_script("lobby_ui.py"),
                         load_script("minigame_ui.py"), lua_probe_overlay, scratch)
        scratch.rmdir()

    def _check_pair(self, stock, source, bridge, lua, lobby, ui, overlay, scratch):
        roster = lobby._lobby_bytes(stock)
        previous = overlay.compose_probe_source(overlay._client_fixes(source, True), bridge)
        lobby._require_roster_pair(roster, previous)
        self.assertEqual(overlay.LOBBY_PAIR, (lobby.SOURCE.upper(), hashlib.sha256(roster).hexdigest().upper()))
        normal, probe, edits = lobby._private_pair(stock, source, bridge, ui, overlay, lua)
        self.assertEqual(lobby._splice_once(normal, ((new, old) for old, new in edits)), roster)
        for old, new in edits:
            self.assertNotIn(old, normal)
            self.assertEqual(normal.count(new), 1)
        for wrong in ((normal, previous), (roster, probe), (normal, probe), (stock, previous)):
            with self.assertRaises(ValueError):
                lobby._require_roster_pair(*wrong)
        for bad in ((normal, source, bridge), (stock, probe, bridge), (stock, source, bridge[:-8])):
            with self.assertRaises(ValueError):
                lobby._private_pair(*bad, ui, overlay, lua)
        with self.assertRaises(ValueError):
            lobby._splice_once(normal, edits)
        with self.assertRaises(ValueError):
            lobby._splice_once(roster, edits + edits[:1])

        # Validate the actual aggregate structure. Load both, never call either.
        width = lua.eval(b"string.dump(function() end)")[8]
        host = lobby._lua51_width(normal, width)
        self.assertEqual(lobby._lua51_width(host, 4), normal)
        lua.compile(host)
        lua.compile(probe)
        self.assertEqual(probe.count(bridge.rstrip()), 1)
        again, paired, _ = lobby._private_pair(stock, source, bridge, ui, overlay, lua)
        self.assertEqual(again, normal)
        self.assertEqual(paired, probe)
        self._round_trip(scratch, normal, probe, roster, previous, lobby)
        return hashlib.sha256(normal).hexdigest(), hashlib.sha256(probe).hexdigest()

    def _round_trip(self, scratch, normal, probe, roster, previous, lobby):
        # Test-only, nonruntime names. Claim a new directory before opening
        # either member: even one existing file or a dangling link must refuse.
        target = scratch / "pair-check"
        files = (target / "normal.bin", target / "probe.lua")

        def identity(path):
            info = path.lstat()
            if path.is_symlink() or getattr(info, "st_file_attributes", 0) & 0x400:
                raise ValueError("Linked or redirected private test path")
            return info.st_dev, info.st_ino

        root = identity(scratch)

        def write_pair(directory, binary, text):
            lobby._require_candidate_pair(binary, text)
            if (str(directory) != str(target) or not scratch.is_absolute()
                    or str(scratch.resolve(strict=True)) != str(scratch) or identity(scratch) != root):
                raise ValueError("Expected exact private scratch directory")
            directory.mkdir()
            owned = identity(directory)
            members = []
            for path, body in zip(files, (binary, text)):
                if identity(directory) != owned:
                    raise ValueError("Private directory changed")
                with path.open("xb") as handle:
                    self.assertEqual(handle.write(body), len(body))
                members.append(identity(path))
            return owned, members

        for wrong in ((roster, previous), (normal, previous), (roster, probe),
                      (normal[:-1], probe), (normal, probe[:-1])):
            with self.assertRaises(ValueError):
                write_pair(target, *wrong)
        for alias in (scratch / "pair-check.", target / ".." / "pair-check", Path("pair-check")):
            with self.assertRaises(ValueError):
                write_pair(alias, normal, probe)
        owned, members = write_pair(target, normal, probe)
        with self.assertRaises(FileExistsError):
            write_pair(target, normal, probe)
        self.assertEqual(set(target.iterdir()), set(files))
        for path, key, body in zip(files, members, (normal, probe)):
            self.assertEqual(identity(target), owned)
            self.assertEqual(identity(path), key)
            self.assertEqual(path.lstat().st_nlink, 1)
            self.assertEqual(path.read_bytes(), body)
        for path, key in zip(files, members):
            self.assertEqual(identity(target), owned)
            self.assertEqual(identity(path), key)
            self.assertEqual(path.lstat().st_nlink, 1)
            path.unlink()
            if path == files[0]:
                # A partial residue must not be completed or overwritten either.
                with self.assertRaises(FileExistsError):
                    write_pair(target, normal, probe)
        self.assertEqual(identity(target), owned)
        target.rmdir()

    def test_the_bridge_is_appended_after_the_probe(self):
        base = b"-- probe\nprobe.loaded\n"
        bridge = BRIDGE_LUA.read_bytes()
        source = lua_probe_overlay.compose_probe_source(base, bridge)
        self.assertTrue(source.startswith(b"-- probe\nprobe.loaded\n\n"))
        self.assertTrue(source.rstrip().endswith(bridge.rstrip()))
        self.assertIn(b"__luaBridgeInstalled", source)
        with self.assertRaises(ValueError):
            lua_probe_overlay.compose_probe_source(base, b"")
        with self.assertRaises(ValueError):
            lua_probe_overlay.compose_probe_source(base, b"one\r\ntwo\n")
        with self.assertRaises(ValueError):
            lua_probe_overlay.compose_probe_source(base, b"\xef\xbb\xbfbridge\n")

    @unittest.skipUnless(
        (LAB / "content/lua-probe/lua-probe.json").is_file()
        and (LAB / "working/OSFR.Client/OSFR Client/UI/ScriptsBase.bin").is_file(),
        "the private client and lua-probe package are not present")
    def test_validate_lua_probe_parses_the_exact_run_source(self):
        proof = lua_probe_overlay.validate_lua_probe(
            LAB / "content/lua-probe", LAB / "working/OSFR.Client/OSFR Client", LAB)
        self.assertEqual(proof["proof"]["bridge_source"], "scripts/lua_bridge.lua")
        self.assertEqual(proof["proof"]["bridge_source_sha256"],
                         hashlib.sha256(BRIDGE_LUA.read_bytes()).hexdigest().upper())
        self.assertEqual(proof["proof"]["run_source_sha256"],
                         hashlib.sha256(proof["run_source"]).hexdigest().upper())
        self.assertGreater(proof["proof"]["run_syntax_token_count"], 359927)
        self.assertTrue(proof["run_source"].rstrip().endswith(BRIDGE_LUA.read_bytes().rstrip()))

    @unittest.skipUnless(LUA and (LAB / "content/lua-probe/lua-probe.json").is_file()
                         and (LAB / "working/OSFR.Client/OSFR Client/UI/ScriptsBase.bin").is_file(),
                         "requires Lua 5.1 and the private client probe")
    def test_atlas_close_can_register_hud_tweens_during_an_update(self):
        source = lua_probe_overlay.validate_lua_probe(
            LAB / "content/lua-probe", LAB / "working/OSFR.Client/OSFR Client", LAB)["run_source"]
        start = source.index(b"  UpdateList = {}")
        end = source.index(b"\nend\n", start)
        harness = source[start:end] + b"""
local ticks = 0
local tween = {Update = function() ticks = ticks + 1 end}
local function finishHide()
  UpdateList["wt-Main.wndAtlas-Y"] = nil
  UpdateList["wt-Main.wndSocial-X"] = tween
  UpdateList["wt-Main.wndSocial-Y"] = tween
end
UpdateList["wt-Main.wndAtlas-Y"] = {Update = finishHide}
OnUpdate()
assert(ticks == 0)
OnUpdate()
assert(ticks == 2)
-- Whichever handler goes first cancels one sibling and replaces the other.
UpdateList = {}
local function change(self)
  ticks = ticks + 1
  UpdateList.a, UpdateList.b, UpdateList.c = nil, nil, tween
end
for _, name in ipairs({"a", "b", "c"}) do UpdateList[name] = {Update = change} end
OnUpdate()
assert(ticks == 3)
OnUpdate()
assert(ticks == 4)
"""
        result = subprocess.run([LUA, "-"], input=harness, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)

    @unittest.skipUnless(LUA and (LAB / "content/lua-probe/lua-probe.json").is_file()
                         and (LAB / "working/OSFR.Client/OSFR Client/UI/ScriptsBase.bin").is_file(),
                         "requires Lua 5.1 and the private client probe")
    def test_chat_before_movie_load_is_delivered_in_order_and_escaped_once(self):
        source = lua_probe_overlay.validate_lua_probe(
            LAB / "content/lua-probe", LAB / "working/OSFR.Client/OSFR Client", LAB)["run_source"]
        # Execute the actual queue, replay and live handlers without starting the game.
        start = source.index(b"  ChatLogQueue = {}")
        end = source.index(b"  function Main_wndChatLog_swfChatLog_OnUserEvent", start)
        harness = b"""
Ui = {GetName = tostring, MakeHtmlSafe = function(s) return (s:gsub("&", "&amp;")) end}
HUD = {PlaySound = function() end}
local movie = {}
GfxCtrl = {Find = function() return movie end}
function movie:Invoke(method, guid, sender, text)
  print(method, guid, text)
end
""" + source[start:end] + b"""
ChatLog.ShowList = function() end
ChatLog:AddChatMessage(7, "NPC", "A & B")
ChatLog:AddWhisper(8, "Friend", "C & D")
ChatLog:AddMessage(nil, "System", "Ready")
print("loaded")
ChatLog.isLoaded = true
ChatLog:ParseQueuedMessages()
ChatLog:ParseQueuedMessages()
ChatLog:AddChatMessage(9, "NPC", "E & F")
"""
        result = subprocess.run([LUA, "-"], input=harness, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.decode().splitlines(), [
            "loaded", "addChatMessege\t_7\tA &amp; B", "AddWhisper\t_8\tC &amp; D",
            "addSystemMessage\t_\tReady", "addChatMessege\t_9\tE &amp; F",
        ])


if __name__ == "__main__":
    unittest.main()
