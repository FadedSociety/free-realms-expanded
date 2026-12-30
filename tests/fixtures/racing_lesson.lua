-- Run the real start-card, status and dialog callbacks; observe the native Go boundary.
local function noop() end
Client = { ContextDepth = 0 }
local row, kind, hosted, starts, cancels, pages = 277, 10, false, 0, 0, 0
local ds = { GetData = function(_, _, col) return ({[4]=kind, [11]=row})[col] end }
DsTable = { Find = function(name) assert(name == 'BaseClient.MiniGame'); return ds end }
Ui = { GetName = tostring, GetString = tostring, IsInLobby = function() return hosted end,
    ObscureScene = noop, StopSoundEmitter = noop, ChangeSoundEmitterVolume = noop,
    PlaySoundFromDefinition = function() return 1 end, OnVehicleTutorialOpened = noop,
    OnVehicleTutorialClosed = noop, CancelPendingEncounter = function() cancels = cancels + 1 end,
    StartPendingEncounter = function() assert(not TutorialDialog.visible); starts = starts + 1 end }
local win = { Show = noop, Hide = noop, SetSize = noop, SetPosition = noop }
Window = { Find = function() return win end, GetCanvasSize = function() return 1152,864 end }
local movie = { Load = noop, Unload = noop, Reset = noop, Invoke = function(_, command)
  if command == 'window.AddPage' then pages = pages + 1 end
end }
GfxCtrl = { Find = function() return movie end }
Context, FunctionStack, NonModalContext = { Push = noop, Pop = noop, Clear = noop }, { Pop = noop },
    { AddContext = noop, RemoveContext = noop }
DataSources, DataSourceConnection, PlayerInfo_DS = {}, { Connect = noop, Disconnect = noop }, { GetDS = function() return ds end }
HUD, Logger, ActivityPortal, VideoWindow, Housing = { hideMain = noop, showMain = noop }, { print = noop }, {}, {}, {}
FirstTimeEvent, FirstTimeEventHandler, SoccerTutorial = {}, { CloseDialog = noop }, {}
BrowserV2, BrowserHandler, PlayerInspect, QuestHandler, MinigameDetail, Lobby = {}, {}, {}, {}, {}, { lobbyGameType = 10 }
Tutorial, TutorialKeys, TutorialMouse, GroupHandler = { HideArrow = noop }, win, win,
    { ModeSwitch = noop, ActivateEncounterRequest = noop, EncounterButtonModeSwitch = noop, DeactivateEncounterRequest = noop }
Options, ScoreScreen, MiniGameStatusHandler, MinigameTitleBar, ObjectiveWindow, Fishing = win, {}, win, win, { SetShowInHub = noop }, {}
RaceItemSlots, RaceMiniMap, DemoScore, DemoHealthBar, RaceBoostBar, UpdateList = win, win, win, win, { SetBoost = noop }, {}
loadUI()
Delegate:AddSupportToClassObject(TutorialDialog, 'TutorialDialog')
local card, tutorial, handler, dialog = MinigameStartScreen, RacingTutorial, MiniGameHandler, TutorialDialog
card.HideBrowser, card.ParseMinigameStartData, card.GetRewardsData, card.GetHighScores = noop, noop, noop, noop
card.GetHighScoreType, card.GetLeaderboardId, handler.CloseStartScreen = noop, noop, noop
local function go(id, gameType)
  row, kind, pages = id, gameType or 10, 0
  card:Show()
  card:StartGame()
end
for id=277,282 do
  local before = starts
  go(id)
  assert(dialog.visible and pages == (id % 2 == 1 and 1 or 6))
  handler:StartPendingGame()
  assert(starts == before)
  dialog.OnUserEvent('Close')
  assert(not dialog.visible and starts == before + 1)
  local echo = id % 2 == 1 and tutorial.StartRacingBasics or tutorial.StartRacingAdvanced
  echo(tutorial); echo(tutorial); dialog.OnUserEvent('Close')
  assert(not dialog.visible and starts == before + 1)
end
-- Server teardown, local forced dismissal and a replacement must not start a stale row.
go(277); handler:EncounterCancelled(); dialog.OnUserEvent('Close')
assert(not dialog.visible and starts == 6 and cancels == 0)
go(277); dialog:Hide(); dialog.OnUserEvent('Close')
assert(starts == 6 and cancels == 1)
go(277); handler.m_Mode = 1; handler:CancelPendingGame(); dialog.OnUserEvent('Close')
assert(starts == 6 and cancels == 2)
go(277); row = 278; dialog.OnUserEvent('Close')
assert(starts == 6 and cancels == 2)
go(277); go(633); dialog.OnUserEvent('Close')
assert(starts == 7 and not dialog.visible)
go(277, 11); go(1032, 13); hosted = true; go(277)
assert(starts == 10 and not dialog.visible and cancels == 2)

-- The legacy offer handler becomes visible before the tutorial table. Exercise
-- its real vehicle and Jobs branches both during load and after publication.
hosted = false
local vehicles, jobs, jobCount = {}, 0, 1
Client, QuestStartHandler, StarCounter, Target = { ContextDepth = 0 }, {}, { Reset = noop }, { setTarget = noop }
ObjectiveWindow.Clear = noop
MiniGameStatusHandler.MiniGameDsName = 'BaseClient.MiniGame'
MiniGameStatusHandler.Connect, MiniGameStatusHandler.SetJobLevel = noop, noop
VehicleBrowser = { Show = function(_, t) vehicles[#vehicles+1] = t end, Connect = noop }
BrowserHandler.DisableHelper = noop
JobScreen = { GetJobCount = function(job) assert(job == 2); return jobCount end }
Ui.TriggerFirstTimeEvent = function(event) assert(event == 'FtesJobsEncounter'); jobs = jobs + 1 end
for phase = 1, 2 do
  if phase == 1 then RacingTutorial = nil else RacingTutorial = tutorial end
  tutorial.previewRow = 277
  local previousStarts, previousCancels = starts, cancels
  kind = 10
  handler:OpenStartScreen()
  assert(vehicles[#vehicles] == 10 and #vehicles == 2 * phase - 1)
  if phase == 1 then assert(tutorial.previewRow == 277) else assert(not tutorial.previewRow) end
  kind = 11
  handler:OpenStartScreen()
  assert(vehicles[#vehicles] == 11 and #vehicles == 2 * phase)
  handler:StartPendingGame()
  assert(starts == previousStarts + 1 and not dialog.visible)
  handler:CancelPendingGame()
  handler:CancelPendingGame()
  assert(cancels == previousCancels + 1)
  handler:EncounterCancelled()
  assert(handler.isEncounterCancelled and cancels == previousCancels + 1)
  kind, jobCount = 4, 1
  handler:OpenStartScreen()
  assert(jobs == phase - 1)
  jobCount = 2
  handler:OpenStartScreen()
  assert(jobs == phase and FirstTimeEvent.FtesJobsEncounterActive and #vehicles == 2 * phase)
end

-- RacingTutorial is published before the start screen and the second dialog.
-- A native Go in each interval must neither open a partial UI nor consume the
-- lesson for the first real offer after initialization.
row, kind, pages = 277, 10, 0
card:Show()
local function earlyGo()
  local before = starts
  handler:StartPendingGame()
  assert(starts == before + 1 and not tutorial.waitingForLesson and not tutorial.previewRow)
  assert(not TutorialDialog.visible and pages == 0)
end
local legacy = { SetDialog = noop }
Delegate:AddSupportToClassObject(legacy, 'TutorialDialog')
MinigameStartScreen, TutorialDialog = nil, legacy
earlyGo()
MinigameStartScreen = card
earlyGo()
TutorialDialog = { SetData = dialog.SetData }
earlyGo()
TutorialDialog.Connect = dialog.Connect
earlyGo()
TutorialDialog = dialog
local before = starts
handler:StartPendingGame()
assert(dialog.visible and pages == 1 and starts == before)
dialog.OnUserEvent('Close')
assert(not dialog.visible and starts == before + 1)
