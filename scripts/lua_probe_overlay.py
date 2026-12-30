"""Validate and replace ScriptsBase.bin only in a fresh run copy."""
import hashlib
import importlib.util
import json
from pathlib import Path

MAX_JSON = 1024 * 1024
BASE = "UI/ScriptsBase.bin"
LOG = "Logs/QuestOfferLuaProbe.log"
HEADER = bytes.fromhex("1b4c75615100010404040800")
SENTINEL = b"probe.scriptsbase.loaded"
BRIDGE_SOURCE = Path(__file__).with_name("lua_bridge.lua")
# The private client built by lobby_ui.py, paired only with its exact source.
LOBBY_PAIR = (
    "D301F2C4206DB9C2A5714D79B703914763383EDD5918DD2087FCB6E1C661956D",
    "91E972FDA5F7EF87EFF3564645CD3CCA36D470FA3C7B2EBF364DDA6F64D26F52",
)


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest().upper()


def read_json(path):
    path = Path(path)
    if path.stat().st_size > MAX_JSON:
        raise ValueError("Lua probe manifest exceeds size bound")
    return json.loads(path.read_text(encoding="utf-8"))


def compose_probe_source(base, bridge):
    """Append the repository's JSON bridge to the validated probe source."""
    if not base or not bridge:
        raise ValueError("Lua probe composition needs the probe and the bridge source")
    if b"\r" in bridge or bridge.startswith(b"\xef\xbb\xbf") or not bridge.strip():
        raise ValueError("Lua bridge source must be UTF-8 Lua without CR bytes or BOM")
    return base.rstrip() + b"\n\n" + bridge.rstrip() + b"\n"


def _dock_card_source(source_bytes):
    # Match lobby_ui._queue_and_dock_ui. Pre-Go removal invalidates the active
    # row and notifies the reward listener, not EncounterCancelled.
    show = b"        self.visible = true\n        if ActivityPortal.isShown or QuestHandler.isQuestWindowShown then"
    hide = b"    Hide = function(self, mode, go)\n      FunctionStack:Pop(FunctionStack.WAIT_FOR_SHOW_MAIN)"
    refresh = b'      self:print("OnRewardsData")\n      self:GetRewardsData()'
    if any(source_bytes.count(anchor) != 1 for anchor in (show, hide, refresh)):
        raise ValueError("Lua probe dock card layout changed")
    source_bytes = source_bytes.replace(show, b"""        self.visible = true
        self.dockOfferId = nil
        if not Ui.IsInLobby() then
          local ok, kind = pcall(self.GetMinigameType, self)
          if ok and kind == 13 then
            local found, id = pcall(self.GetMinigameId, self)
            if found and (id == 1032 or id == 1033 or id == 1034) then
              self.dockOfferId = id
            end
          end
        end
        if ActivityPortal.isShown or QuestHandler.isQuestWindowShown then""", 1)
    source_bytes = source_bytes.replace(hide, b"""    Hide = function(self, mode, go)
      local card = MinigameStartScreen
      card.dockOfferId = nil
      -- The sliding reward row can hover under a stationary cursor after X.
      -- Let the tooltip release its own context before the movie pops the card.
      if card.visible and Client.ContextDepth > 1 and Context:IsCurrent("ToolTipHandler:InvokeHideToolTip")
          and Context.mList[Client.ContextDepth - 1].Name == card.CONTEXT_HIDE then
        local action = tonumber(mode)
        local token = ToolTipInvoker.tooltipData.hashKey
        if action ~= 0 and action ~= 1 and action ~= 3 and token ~= nil then
          TooltipMethods:Hide(token)
        end
      end
      FunctionStack:Pop(FunctionStack.WAIT_FOR_SHOW_MAIN)""", 1)
    return source_bytes.replace(refresh, b"""      self:print("OnRewardsData")
      local oldCount = #self.RewardsData
      self:GetRewardsData()
      local offered = self.dockOfferId
      if offered then
        local ok, kind = pcall(self.GetMinigameType, self)
        local found, id = pcall(self.GetMinigameId, self)
        if not ok or not found or kind ~= 13 or id ~= offered then
          self.dockOfferId = nil
          if ok and found and kind == -1 and id == -1 and oldCount > 0 and #self.RewardsData == 0
              and self.m_Enabled and self.visible and not Ui.IsInLobby() and not Context.block
              and Client.ContextDepth == 1 and Context:IsCurrent(self.CONTEXT_HIDE)
              and not ScoreScreen.screenShown and not ActivityPortal.isShown and not MinigameDetail.visible
              and not BrowserV2.visible and not MiniGameStatusHandler.dontShowMain then
            self:Hide(2, false)
            if Client.ContextDepth == 0 and not self.visible and not MiniGameStatusHandler.dontShowMain then
              MiniGameStatusHandler.currentMiniGameType = -1
              HUD:showMain()
            end
            return
          end
        end
      end""", 1)


def validate_lua_probe(package, original_client, lab):
    """Verify the source-only package without touching the shared client."""
    if package is None:
        return None
    package, lab, original_client = (Path(x).resolve() for x in (package, lab, original_client))
    if package != (lab / "content/lua-probe").resolve():
        raise ValueError("Lua probe package must be lab/content/lua-probe")

    manifest_path = package / "lua-probe.json"
    manifest = read_json(manifest_path)
    if (manifest.get("schema_version"), manifest.get("kind"), manifest.get("client_target"),
            manifest.get("log_relative_path"), manifest.get("load_command"),
            manifest.get("manual_load_required")) != (
            3, "quest-offer-lua-probe", BASE, LOG, None, False):
        raise ValueError("Lua probe manifest schema/target/load mode mismatch")
    if manifest.get("native_client_load_tested") is not False or manifest.get("source_luac_used") is not False:
        raise ValueError("Lua probe source provenance flags mismatch")

    toolchain_path = (package / manifest.get("toolchain", "")).resolve()
    toolchain_root = (lab / "tools/lua-probe").resolve()
    if not toolchain_path.is_relative_to(toolchain_root) or not toolchain_path.is_file():
        raise ValueError("Lua probe toolchain manifest path mismatch")
    toolchain = read_json(toolchain_path)
    if (toolchain.get("runtime"), toolchain.get("source_format"),
            toolchain.get("source_luac_used"), toolchain.get("native_client_load_tested")) != (
            "embedded Lua 5.1", "UTF-8 Lua 5.1 source without BOM", False, False):
        raise ValueError("Lua probe source/runtime provenance mismatch")
    if digest(toolchain_path) != manifest.get("toolchain_sha256"):
        raise ValueError("Lua probe toolchain manifest hash mismatch")

    base = (original_client / BASE).resolve()
    if not base.is_relative_to(original_client):
        raise ValueError("Lua probe original ScriptsBase.bin path mismatch")
    base_hash = digest(base)
    original = manifest.get("original_scriptsbase_sha256")
    lobby_fix = (original, base_hash) == LOBBY_PAIR
    if base_hash != original and not lobby_fix:
        raise ValueError("Lua probe original ScriptsBase.bin hash mismatch")
    if base.read_bytes()[:len(HEADER)] != HEADER:
        raise ValueError("Lua probe original Lua bytecode header mismatch")

    source_name = manifest.get("source_file")
    if source_name != Path(BASE).name:
        raise ValueError("Lua ScriptsBase source filename mismatch")
    source = (package / source_name).resolve()
    if not source.is_relative_to(package) or not source.is_file():
        raise ValueError("Lua probe source path mismatch")
    source_bytes = source.read_bytes()
    source_hash = manifest.get("scriptsbase_source_sha256")
    if (digest(source) != source_hash or not source_bytes
            or source_bytes.startswith(b"\xef\xbb\xbf")):
        raise ValueError("Lua ScriptsBase source hash/encoding mismatch")
    if SENTINEL not in source_bytes.splitlines()[0] or b"probe.loaded" not in source_bytes:
        raise ValueError("Lua ScriptsBase source lacks its first-line sentinel or appended probe")

    probe_name = manifest.get("probe_source_file")
    if probe_name != "QuestOfferLuaProbe.lua":
        raise ValueError("Lua probe source filename mismatch")
    probe_source = (package / probe_name).resolve()
    if (not probe_source.is_relative_to(package) or not probe_source.is_file()
            or digest(probe_source) != manifest.get("probe_source_sha256")):
        raise ValueError("Lua probe append-source hash mismatch")
    syntax = toolchain.get("syntax_checker", {})
    if (syntax.get("source_sha256") != source_hash
            or syntax.get("sha256") != manifest.get("syntax_checker_sha256")
            or syntax.get("token_count") != manifest.get("syntax_token_count")
            or manifest.get("syntax_source_sha256") != source_hash):
        raise ValueError("Lua 5.1 syntax-check provenance mismatch")

    source_bytes = _client_fixes(source_bytes, lobby_fix)

    # Parse the exact bytes the disposable client will receive.
    bridge = BRIDGE_SOURCE.resolve()
    if not bridge.is_file():
        raise ValueError("Lua bridge source is missing")
    bridge_bytes = bridge.read_bytes()
    composed = compose_probe_source(source_bytes, bridge_bytes)
    checker_path = (toolchain_path.parent / syntax.get("path", "")).resolve()
    if (not checker_path.is_relative_to(toolchain_root) or not checker_path.is_file()
            or digest(checker_path) != manifest.get("syntax_checker_sha256")):
        raise ValueError("Lua 5.1 syntax checker file mismatch")
    spec = importlib.util.spec_from_file_location("lua51_check", checker_path)
    checker = importlib.util.module_from_spec(spec)
    try:
        spec.loader.exec_module(checker)
        composed_tokens = checker.check(composed.decode("utf-8"))
    except Exception as error:
        raise ValueError(f"Lua probe+bridge syntax check failed: {error}") from error
    if not isinstance(composed_tokens, int) or composed_tokens <= 0:
        raise ValueError("Lua probe+bridge syntax check returned no tokens")
    composed_hash = hashlib.sha256(composed).hexdigest().upper()
    bridge_hash = hashlib.sha256(bridge_bytes).hexdigest().upper()

    legacy = manifest.get("legacy_failed_bytecode", {})
    legacy_path = (package / legacy.get("path", "")).resolve()
    if (not legacy_path.is_relative_to(package) or not legacy_path.is_file()
            or digest(legacy_path) != legacy.get("sha256")):
        raise ValueError("archived W70 bytecode proof mismatch")

    return {
        "source": source,
        "target": BASE,
        "log_relative_path": LOG,
        "original_sha256": base_hash,
        "source_sha256": source_hash,
        "probe_source_sha256": manifest["probe_source_sha256"],
        "run_source": composed,
        "run_source_sha256": composed_hash,
        "bridge_source_sha256": bridge_hash,
        "load_command": None,
        "proof": {
            "package": str(package),
            "manifest_sha256": digest(manifest_path),
            "original_scriptsbase_sha256": base_hash,
            "quickplay_lobby_subscription": lobby_fix,
            "scriptsbase_source_sha256": source_hash,
            "probe_source_sha256": manifest["probe_source_sha256"],
            "toolchain_sha256": manifest["toolchain_sha256"],
            "stable_update_dispatch": True,
            "queued_chat_repaired": True,
            "bridge_source": "scripts/lua_bridge.lua",
            "bridge_source_sha256": bridge_hash,
            "run_source_sha256": composed_hash,
            "run_syntax_token_count": composed_tokens,
            "load_command": None,
            "manual_load_required": False,
            "native_client_load_tested": False,
            "log_relative_path": LOG,
        },
    }


def _client_fixes(source_bytes, lobby_fix):
    # Before the chat movie loads, AddMessage queues an out-of-scope htmlSafe
    # (nil). Preserve the raw message as AddWhisper does. The normal display
    # path escapes it once when the queue drains. Only change the run copy.
    queued = b"        obj.msg = htmlSafe\n"
    if source_bytes.count(queued) != 1:
        raise ValueError("Lua probe chat queue anchor changed")
    source_bytes = source_bytes.replace(queued, b"        obj.msg = msg\n", 1)

    # An Atlas close removes its own tween, then HUD:showMain registers Social tweens.
    # Lua 5.1 can no longer find the removed key after the insertions rehash UpdateList.
    # Keep frame order, skip cancellations and defer new/replaced handlers one frame.
    update = b"""  function OnUpdate()
    for x in pairs(UpdateList) do
      UpdateList[x]:Update()
    end
  end"""
    if source_bytes.count(update) != 1:
        raise ValueError("Lua probe frame dispatcher anchor changed")
    source_bytes = source_bytes.replace(update, b"""  local names, handlers = {}, {}
  function OnUpdate()
    local count = 0
    for name, handler in pairs(UpdateList) do
      count = count + 1
      names[count], handlers[count] = name, handler
    end
    for i = 1, count do
      local name, handler = names[i], handlers[i]
      names[i], handlers[i] = nil, nil
      if UpdateList[name] == handler then
        handler:Update()
      end
    end
  end""", 1)

    # The probe replaces the entire UI, so mirror the paired client's two
    # subscription changes. The source already has the conditional lookup
    # in LobbyGameListUpdated and the queued-message repair above.
    if lobby_fix:
        for anchor in (
            b"self:EnableScriptEvents(self.gameDS)\n      Ui.CreateNewLobbyGame()",
            b"self.waitingForMyGameInDS = false\n          self:DisableScriptEvents(self.gameDS)",
        ):
            if source_bytes.count(anchor) != 1:
                raise ValueError("Lua probe Quickplay listener anchor changed")
            source_bytes = source_bytes.replace(anchor, anchor.replace(b"self.gameDS", b"self.lobbyDS"), 1)
        # Match lobby_ui._communicator_claims: OK is not a gift, and an
        # in-flight claim must not consume a second message before its reply.
        claim = b"""      elseif tonumber(c) == tonumber(GaqTypes.Claim) then
        ClaimHandler:ClaimItem(b, 1)
      end
      CommunicatorHandler:removeMessageById(b)"""
        if source_bytes.count(claim) != 1:
            raise ValueError("Lua probe Communicator claim callback changed")
        source_bytes = source_bytes.replace(claim, b"""      elseif c == GaqTypes.Claim then
        if Context:GetBlocked() then
          return
        end
        ClaimHandler:ClaimItem(b, 1)
      end
      for i, message in ipairs(CommunicatorHandler.messages) do
        if message.type == c and tonumber(message.gaqId) == tonumber(b) then
          CommunicatorHandler:removeMessage(i)
          return
        end
      end""", 1)
        # Match flash_sound_commands in lobby_ui.py. The legacy movie calls
        # PlaySound(soundDefId, volume, pitch) or PlaySound(HUD button name).
        for command in (b"PlaySound", b"StopSound", b"PauseSound", b"ResumeSound"):
            prefix = b"      function MiniGameFlash.commands." + command + b"("
            if source_bytes.count(prefix) != 1:
                raise ValueError("Lua probe sound callback changed")
            start = source_bytes.index(prefix)
            end = source_bytes.index(b"\n      end", start)
            if command == b"PlaySound":
                body = b"""path, volume, pitch)
        local id = tonumber(path)
        if id then
          MiniGameFlash.sounds[path] = UiSoundHandler:PlayMiniGameSound(id, tonumber(volume))
        else
          HUD:PlaySound(path)
        end"""
            else:
                body = b"path)\n        UiSoundHandler:" + command + b"(tonumber(path))"
            source_bytes = source_bytes[:start] + prefix + body + source_bytes[end:]
        # Selection reads a snapshot before the queue stats reply. Re-read on
        # entry to Invite Friends, then only repaint the active row on updates.
        update = b"    QueuesUpdated = function(self)\n"
        roster = b'      self.paneBottom:Invoke("showBackButton")\n    end,\n    EnterQueue = function(self)'
        if source_bytes.count(update) != 1 or source_bytes.count(roster) != 1:
            raise ValueError("Lua probe queue update anchors changed")
        source_bytes = source_bytes.replace(update, update + b"""      if not self.isShown or not self.matchmaking or not self.paneTop or not self.paneBottom then
        return
      end
      if self.myMode == 6 then
        local ds = DsTable.Find(self.queuesDS)
        if ds and self.currentQueueID and self.selectedGame == tostring(self.currentQueueID) then
          for i = 0, ds:GetRowCount() - 1 do
            if tostring(ds:GetData(i, 0)) == self.selectedGame then
              local wait = tostring(ds:GetData(i, 16))
              local label = string.gsub(Ui.GetString("InQueue"), "@1 ", "", 1)
              self.paneBottom:Invoke("setGameOption", 2, label, tostring(ds:GetData(i, 15)))
              self.paneBottom:Invoke("setGameOption", 3, Ui.GetString("AvgWait"), wait == "0" and "-" or wait)
              return
            end
          end
        end
        return
      end
""", 1)
        source_bytes = source_bytes.replace(roster, roster.replace(
            b"\n    end,", b"\n      self:QueuesUpdated()\n    end,"), 1)
        source_bytes = _dock_card_source(source_bytes)
        # Match the arena-only branch in lobby_ui.defer_arena_map.
        close = b"          Housing:OnUpdateHousingInstanceInfo()\n        else\n          HUD:showMain()"
        if source_bytes.count(close) != 1:
            raise ValueError("Lua probe score exit anchor changed")
        source_bytes = source_bytes.replace(close, b"""          Housing:OnUpdateHousingInstanceInfo()
        elseif self.lastGameType == 10 or self.lastGameType == 11
            or self.lastGameType == 12 or self.lastGameType == 13 then
          HUD.mainShown = false
        else
          HUD:showMain()""", 1)

    return source_bytes


def apply_lua_probe(validated, client, run, lab):
    """Write the validated probe+bridge source only into a new disposable run client."""
    if validated is None:
        return None
    client, run, lab = Path(client).resolve(), Path(run).resolve(), Path(lab).resolve()
    runs_root = (lab / "runs").resolve()
    if client != run / "client" or run == runs_root or not run.is_relative_to(runs_root):
        raise ValueError("Lua probe target must be a new disposable run client")
    if any((run / name).exists() for name in ("server-stdout.log", "client-stdout.log", "external-inputs.jsonl")):
        raise ValueError("Cannot apply Lua probe to an active or existing run")

    base = (client / BASE).resolve()
    if not base.is_relative_to(client) or not base.is_file() or digest(base) != validated["original_sha256"]:
        raise ValueError("Run-copy ScriptsBase.bin changed before Lua probe application")
    source = Path(validated["source"]).resolve()
    if digest(source) != validated["source_sha256"]:
        raise ValueError("Lua probe source changed after validation")
    run_source = validated["run_source"]
    if (not isinstance(run_source, bytes)
            or hashlib.sha256(run_source).hexdigest().upper() != validated["run_source_sha256"]):
        raise ValueError("Lua probe+bridge source changed after validation")
    if validated["target"] != BASE:
        raise ValueError("Lua probe target mismatch")
    log = (client / validated["log_relative_path"]).resolve()
    if not log.is_relative_to(client):
        raise ValueError("Lua probe log path escapes run client")
    log.unlink(missing_ok=True)
    base.write_bytes(run_source)
    base_after = digest(base)
    if base_after != validated["run_source_sha256"]:
        raise ValueError("Run-copy ScriptsBase source replacement hash mismatch")

    proof = dict(validated["proof"])
    proof.update(
        run_target=str(base),
        run_source_sha256=base_after,
        run_scriptsbase_sha256_before=validated["original_sha256"],
        run_scriptsbase_sha256_after=base_after,
        run_log=str(log),
    )
    return proof
