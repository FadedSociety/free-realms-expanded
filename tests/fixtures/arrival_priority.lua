-- The client's Show does not imply MoveToFront. Keep distinct stacking and visibility.
local depth, starts, finishes, flushes = 0, 0, 0, 0
local function noop() end
local function size() return 1152, 864 end
local windows = {}
local function find(name)
  assert(name)
  if not windows[name] then
    windows[name] = {
      depth = 0, GetSize = size, GetCanvasSize = size, SetPosition = noop, SetSize = noop,
      MoveToFront = function(w) depth = depth + 1; w.depth = depth end,
      Show = function(w) w.visible = true end, Hide = function(w) w.visible = false end
    }
  end
  return windows[name]
end
Window = { Find = find, GetCanvasSize = size }
Ui = { GetName = tostring, GetString = tostring, PlaySoundFromDefinition = noop, ObscureScene = noop }
local movie = { Load = noop, Unload = noop, Reset = noop, SetLimitAdvance = noop }
function movie:Invoke(action, _, file)
  if action == 'playZoneAnimation' then
    assert(file == 'seaside_notification.swf'); starts = starts + 1
  elseif action == 'reset' then finishes = finishes + 1 end
end
GfxCtrl = { Find = function() return movie end }
WindowTweener, Logger = { Create = noop }, { print = noop }
Context, NonModalContext = { Push = noop }, { AddContext = noop }
ClickBlocker, HUD = { Show = noop }, { hideMain = noop, PlaySound = noop }
ActivityPortal, Housing, VideoWindow, MiniGameHandler, QuestHandler = {}, {}, {}, {}, {}
DataSourceConnection, DataSources = { Connect = noop }, {}
PlayerInfo_DS = { GetDS = function() return { GetData = function() return 1 end } end }
BrowserHandler, BrowserV2, PlayerInspect, FirstTimeEvent = {}, {}, {}, {}
loadUI()
local notice, detail, card = NotificationHandler, MinigameDetail, MinigameStartScreen
local banner = find(notice.m_windowName)
notice.FlushLevelUpQueue = function() flushes = flushes + 1 end
detail.Populate = noop
card.GetRewardsData, card.GetHighScores, card.ParseMinigameStartData = noop, noop, noop
card.GetHighScoreType, card.GetLeaderboardId, card.GetMinigameType = noop, noop, noop

-- Arrival first, immediate physical chooser, then early chooser close.
notice:LoadingZone(6)
assert(banner.visible and starts == 1 and depth == banner.depth)
Lobby.isShown, Lobby.wndLeft, Lobby.swfLeft = true, Lobby.wndLeftSoccer, Lobby.swfLeftSoccer
Lobby:OnResize(true)
assert(Lobby.wTop.depth > banner.depth and Lobby.wBottom.depth > banner.depth)
Lobby.wTop:Hide(); Lobby.wBottom:Hide(); Lobby.isShown = false
assert(banner.visible and finishes == 0 and flushes == 0)
notice:Close()
assert(not banner.visible and finishes == 1 and flushes == 1)

-- Normal expiry must not raise another window on later layouts.
local before = depth
Lobby.isShown = true; Lobby:OnResize(true)
assert(depth == before)
Lobby.leftPaneShown = 1; Lobby.wLeft:Show()
notice:LoadingZone(6)
assert(Lobby.wLeft.depth > banner.depth and Lobby.wTop.depth > banner.depth)
notice:Close(); Lobby.isShown = false

-- A zone beneath details and a start card may expire without moving either.
notice:LoadingZone(6)
detail:Show(20)
assert(detail.GetWindow().depth > banner.depth)
detail.visible = false
card:Show()
assert(card.GetWindow().depth > banner.depth)
notice:Close()
assert(card.GetWindow().visible and finishes == 3 and flushes == 3)
notice:LoadingZone(6)
assert(card.GetWindow().depth > banner.depth and starts == 4)
-- An objective reusing the notification movie still owns the foreground.
notice:ObjectiveComplete('Complete')
card.visible = false; detail:Show(20)
assert(depth == banner.depth and finishes == 3 and flushes == 3)
