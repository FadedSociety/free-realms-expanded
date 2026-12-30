"""Prepare a separate, source-only minigame UI from the private Lua 5.1 probe.

    python -I minigame_ui.py <probe source> <new private source>
"""
import hashlib
from pathlib import Path
import sys


SOURCE = "652e0fdb6a864809f370623d6f19009b36b4b02fe8802693b0be4f38a1d27fde"


def patch(source: bytes) -> bytes:
    if hashlib.sha256(source).hexdigest() != SOURCE:
        raise ValueError("Expected the original private Lua probe source")

    return _racing_lesson(_arrival_priority(_garage(source)))


def _racing_events(source: bytes) -> bytes:
    # Both native Go paths send 41/108. Until then KartService::tick holds the
    # grid in Preparing. A 33/2 state report is not a dialog acknowledgement.
    # MiniGameHandler is published before RacingTutorial. During that interval
    # keep both native entry points and both cancellation paths intact.
    start = source.index(b"  MiniGameHandler = {")
    end = source.index(b"\n  }", start)
    handler = source[start:end]
    handler = handler.replace(b"      Ui.StartPendingEncounter()", b"""      if RacingTutorial then
        RacingTutorial:StartPending()
      else
        Ui.StartPendingEncounter()
      end""", 1)
    cancel = b"      if RacingTutorial then RacingTutorial:CancelLesson() end\n"
    flag = b"      self.isEncounterCancelled = true\n"
    handler = handler.replace(flag, flag + cancel, 1)
    stop = b"      Ui.CancelPendingEncounter()\n"
    handler = handler.replace(stop, cancel + stop, 1)
    opened = b'      Logger:print("minigamehandler.lua", "### OpenStartScreen")'
    handler = handler.replace(opened, b"      if RacingTutorial then RacingTutorial:NewOffer() end\n" + opened, 1)
    # MinigameStartScreen is installed after the complete tutorial table.
    later = source[end:].replace(b"Ui.StartPendingEncounter()", b"RacingTutorial:StartPending()", 1)
    shown = b"        self.visible = true\n        if ActivityPortal.isShown or QuestHandler.isQuestWindowShown then"
    later = later.replace(shown, b"        RacingTutorial:NewOffer()\n" + shown, 1)
    source = source[:start] + handler + later

    # Only the movie's Close action is consent to start. A programmatic hide,
    # offer replacement or server cancellation must not launch a race.
    dialog = source.index(b"  TutorialDialog = {", source.index(b"  RacingTutorial = {"))
    after = source[dialog:].replace(b"    Hide = function(self)\n", b"    Hide = function(self, accepted)\n", 1)
    after = after.replace(b'self:CallDelegate("OnHideTutorialDialog")',
                          b'self:CallDelegate("OnHideTutorialDialog", accepted)', 1)
    after = after.replace(b'elseif a == "Close" then\n        TutorialDialog:Hide()',
                          b'elseif a == "Close" then\n        TutorialDialog:Hide(true)', 1)
    return source[:dialog] + after


# kart_rows.json: the three tutorial tracks each have a basic and advanced row.
_LESSON_FIELDS = b"""    lessonModes = { [277] = 1, [278] = 2, [279] = 1, [280] = 2, [281] = 1, [282] = 2 },
    PendingRow = function(self)
      -- The older dialog has delegates but no SetData. Its replacement is
      -- visible before Delegate finishes installing Connect and CallDelegate.
      if not (MinigameStartScreen and TutorialDialog and TutorialDialog.SetData
          and TutorialDialog.Connect and TutorialDialog.CallDelegate) then
        return
      end
      if not Ui.IsInLobby() and MinigameStartScreen:GetMinigameType() == 10 then
        return MinigameStartScreen:GetMinigameId()
      end
    end,
    CancelLesson = function(self)
      if self.waitingForLesson then
        self.waitingForLesson = false
        if TutorialDialog.connectedObject == self then
          TutorialDialog:Hide()
        end
      end
    end,
    NewOffer = function(self)
      self:CancelLesson()
      self.previewRow = nil
    end,
    StartPending = function(self)
      if self.previewRow then return end
      local row = self:PendingRow()
      local mode = self.lessonModes[row]
      if not mode then
        Ui.StartPendingEncounter()
      elseif not MiniGameHandler.isEncounterCancelled then
        self.previewRow = row
        self.waitingForLesson = true
        self:Show(mode)
      end
    end,
"""


def _racing_lesson(source: bytes) -> bytes:
    source = _racing_events(source)
    start = source.index(b"  RacingTutorial = {")
    end = source.index(b"\n  }", start)
    tutorial = source[start:end]
    # The gateway also echoes StartRacing* after Go. Do not open a second
    # lesson over the countdown; the next actual offer resets the guard.
    for name in (b"StartRacingBasics", b"StartRacingAdvanced"):
        header = b"    " + name + b" = function(self)\n"
        tutorial = tutorial.replace(header, header + b"      if self.previewRow then return end\n", 1)
    tutorial = tutorial.replace(b"    Hide = function(self)\n", b"    Hide = function(self, accepted)\n", 1)
    closed = b"      Ui.OnVehicleTutorialClosed()\n"
    tutorial = tutorial.replace(closed, closed + b"""      if self.waitingForLesson then
        self.waitingForLesson = false
        if not MiniGameHandler.isEncounterCancelled and self:PendingRow() == self.previewRow then
          if accepted == true then
            Ui.StartPendingEncounter()
          else
            Ui.CancelPendingEncounter()
          end
        end
      end
""", 1)
    header = b"  RacingTutorial = {\n"
    return source[:start] + header + _LESSON_FIELDS + tutorial[len(header):] + source[end:]


_ARRIVAL_FIELDS = b"""    PrioritizeOffer = function(self)
      if not self.zonePlaying then
        return
      end
      if MinigameStartScreen and MinigameStartScreen.visible then
        MinigameStartScreen.GetWindow():MoveToFront()
      elseif Lobby and Lobby.isShown and Lobby.wTop then
        Lobby.wTop:MoveToFront()
        if Lobby.myMode ~= 7 then
          Lobby.wBottom:MoveToFront()
        end
        if Lobby.leftPaneShown == 1 then
          Lobby.wLeft:MoveToFront()
        end
      elseif MinigameDetail and MinigameDetail.visible then
        MinigameDetail.GetWindow():MoveToFront()
      end
    end,
"""


def _initializer(owner: bytes) -> bytes:
    """Assign the same fields to the still-private Windows receiver in R0."""
    fields = {b"RacingTutorial": _LESSON_FIELDS, b"NotificationHandler": _ARRIVAL_FIELDS}[owner]
    # Only field boundaries have a trailing comma and a four-space indent.
    rows = fields.removeprefix(b"    ").removesuffix(b",\n").split(b",\n    ")
    return b"local receiver = ...\n" + b"\n".join(b"receiver." + row for row in rows)


def _arrival_priority(source: bytes) -> bytes:
    # Let the zone movie run to its own notificationFinished, even if the player
    # closes the chooser first. Never reset the movie or flush the level-up queue.
    start = source.index(b"  NotificationHandler = {")
    end = source.index(b"\n  }", start)
    notices = source[start:end]
    for method in (b"Open", b"Close"):
        header = b"    " + method + b" = function(self)\n"
        notices = notices.replace(header, header + b"      self.zonePlaying = false\n", 1)
    zone = b"    LoadingZone = function(self, zoneId)"
    notices = notices.replace(zone, _ARRIVAL_FIELDS + zone, 1)
    play = b'        movie:Invoke("playZoneAnimation",'
    notices = notices.replace(play, b"""        self.zonePlaying = true
        self:PrioritizeOffer()
""" + play, 1)
    source = source[:start] + notices + source[end:]
    # The opposite order: the player opened a game during the entrance animation.
    for owner, shown in ((b"MinigameDetail", b"self.GetWindow():Show()"),
                         (b"Lobby", b"self.wTop:Show()"),
                         (b"MinigameStartScreen", b"self.GetWindow():Show()")):
        at = source.index(shown, source.index(b"  " + owner + b" = {")) + len(shown)
        source = source[:at] + b"\n      NotificationHandler:PrioritizeOffer()" + source[at:]
    return source


def _garage(source: bytes) -> bytes:
    start = source.index(b"  VehicleGarage = {")
    end = source.index(b"  VehicleBrowser = {", start)
    garage = source[start:end]
    # GetRowCount changes the live vehicle filter. Sample both categories only
    # on entry, before Show populates the initial browser and restores its filter.
    garage = garage.replace(b"      self.LAST_SELECTED_BROWSER = 2\n", b"", 1)
    entry = b"      self:BuildNavigation(mode)"
    garage = garage.replace(entry, b"""      self.hasRacing = VehicleBrowser:GetRowCount(self.TYPE_RACING) > 0
      self.hasDerby = VehicleBrowser:GetRowCount(self.TYPE_DEMO) > 0
""" + entry, 1)
    # NavigationHandler:Show resets the movie, including on resize and reveal.
    buttons = b"      NavigationHandler:AddBarButton(3, 3, nil, 1)"
    garage = garage.replace(buttons, b"""      if not self.hasRacing then
        NavigationHandler:DisableNavigationButton(self.MODE_RACECAR_BROWSER, 1)
      end
      if not self.hasDerby then
        NavigationHandler:DisableNavigationButton(self.MODE_DEMODERB_BROWSER, 1)
      end
      if not mode and self.CURRENT_MODE then
        NavigationHandler:SelectButton(self.CURRENT_MODE, 1)
      end
""" + buttons, 1)
    first = garage.index(b"      local bType = 0")
    show = garage.index(b"        VehicleBrowser:Show(bType,", first)
    garage = garage[:first] + b"""      local bType = self.hasRacing and self.TYPE_RACING or self.hasDerby and self.TYPE_DEMO
      if bType then
        self.LAST_SELECTED_BROWSER = bType + 1
""" + garage[show:]
    # Ignore a queued SwitchTo event for an unavailable type before hiding parts.
    switch = b"      if mode == self.CURRENT_MODE and not forced then"
    garage = garage.replace(switch, b"""      if (mode == self.MODE_RACECAR_BROWSER and not self.hasRacing)
          or (mode == self.MODE_DEMODERB_BROWSER and not self.hasDerby) then
        return
      end
""" + switch, 1)
    return source[:start] + garage + source[end:]


if __name__ == "__main__":
    patched = patch(Path(sys.argv[1]).read_bytes())
    with Path(sys.argv[2]).open("xb") as output:
        output.write(patched)
