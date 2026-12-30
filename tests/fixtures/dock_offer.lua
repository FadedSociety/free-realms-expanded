-- Show, Hide, the two row getters and both reward methods come from the client.
local card = MinigameStartScreen
local kind, id, count, lobby, current, loaded, nested, takeover
local hud, disconnected, decline, closed, go, updates
local packets, raised
local function noop() end
Housing, VideoWindow, PlayerInspect, QuestHandler, FirstTimeEvent = {}, {}, {}, {}, {}
MiniGameHandler, MiniGameStatusHandler, BrowserHandler, BrowserV2 = {}, {}, {}, {}
ScoreScreen, ActivityPortal, MinigameDetail, Lobby = {}, {}, {}, {lobbyGameType=0}
Client = {}
Context = {
  Push=function(_, name) current=name; Client.ContextDepth=1 end,
  IsCurrent=function(_, name) return current==name end,
  Pop=function() current=takeover; Client.ContextDepth=takeover and 1 or 0 end,
}
NonModalContext = {AddContext=noop, RemoveContext=noop}
HUD = {hideMain=noop, showMain=function() hud=hud+1 end}
Ui = {IsInLobby=function() return lobby end, ObscureScene=noop,
      CancelPendingEncounter=function() packets=packets..'C'; decline=decline+1 end,
      MinigameScreenClosed=function() packets=packets..'X'; closed=closed+1 end,
      StartPendingEncounter=function() packets=packets..'G'; go=go+1 end, TutorialCancelled=noop, OnObjectiveEvent=noop}
DataSourceConnection = {Connect=noop, Disconnect=function() disconnected=disconnected+1 end}
DataSources, DS_MINI_GAME_REWARD_PREVIEW_ENTRIES = {items='rows'}, 'items'
local rewards = {GetRowCount=function() return count end, GetColumnCount=function() return 0 end,
                 GetData=function() return 0 end}
local game = {GetData=function(_, row, column)
  assert(row==0)
  if column==4 then return kind end
  assert(column==11)
  if id=='error' then error('row removed') end
  return id
end}
DsTable = {Find=function(name)
  if name=='rows' then return rewards end
  assert(name=='BaseClient.MiniGame')
  if kind then return game end
end}
PlayerInfo_DS = {GetDS=function() return {GetData=function() return 1 end} end}
Window = {GetCanvasSize=function() return 800, 600 end}
local swf = {Load=function() loaded=true end, Unload=function() assert(loaded); loaded=false end,
             Invoke=function(_, verb)
               assert(loaded, 'called movie after unload')
               if verb=='window.updateListData' then updates=updates+1 end
             end}
card.GetWindow = function()
  return {Show=noop, SetSize=noop, Hide=noop, MoveToFront=function() raised=raised+1 end}
end
card.GetSwf = function() return swf end
card.GetHighScores, card.GetHighScoreType, card.GetLeaderboardId = noop, noop, noop
card.print, card.ParseMinigameStartData, card.HideBrowser = noop, noop, noop
card.CONTEXT_HIDE, card.MODE_SHOW_FROM_MARKETPLACE = 'MinigameStartScreen', 1
local function refresh(t, map, rows)
  kind, id, count = t, map, rows
  card:OnRewardsData()
end
FunctionStack = {Pop=function()
  if nested then nested=false; refresh(-1,-1,0) end
end}
local function offer(t, map, rows, inLobby)
  current, takeover, Client.ContextDepth, Context.block = nil, nil, 0, false
  kind, id, count, lobby = t, map, rows, inLobby or false
  hud, disconnected, decline, closed, go, updates = 0, 0, 0, 0, 0, 0
  packets, raised = '', 0
  card.m_Enabled, card.visible, MiniGameStatusHandler.dontShowMain = true, false, false
  card:Show()
  assert(loaded and card.visible and current==card.CONTEXT_HIDE)
end
local function retained()
  assert(loaded and hud==0 and disconnected==0 and decline==0 and closed==0 and go==0 and updates>0)
end
for map=1032,1034 do
  offer(13,map,4); refresh(13,map,4); refresh('-1','-1',0)
  assert(not loaded and not card.visible and Client.ContextDepth==0 and disconnected==2)
  assert(hud==1 and decline==0 and closed==0 and go==0 and updates==1)
  assert(packets=='')
end
offer(13,1032,4); refresh(13,1032,0); retained()
offer(13,1032,0); refresh(-1,-1,0); retained()
offer(13,1032,4,true); lobby=false; refresh(-1,-1,0); retained()
offer(10,1032,4); refresh(-1,-1,0); retained()
offer(13,1035,4); refresh(-1,-1,0); retained()
offer(13,1032,4); refresh(13,1033,4); refresh(-1,-1,0); retained()
offer(13,1032,4); refresh(nil,nil,0); retained()
offer(13,1032,4); refresh(-1,'error',0); retained()
offer(13,1032,4); refresh(-1,1032,0); retained()
offer(13,1032,4); refresh(13,-1,0); retained()
offer(13,1032,4); refresh(-1,-1,4); retained()
for _, guard in ipairs({{Context,'block'}, {BrowserV2,'visible'}, {ScoreScreen,'screenShown'},
                        {ActivityPortal,'isShown'}, {MinigameDetail,'visible'}, {MiniGameStatusHandler,'dontShowMain'}}) do
  offer(13,1032,4); guard[1][guard[2]]=true; refresh(-1,-1,0); retained(); guard[1][guard[2]]=false
end
offer(13,1032,4); current='other'; refresh(-1,-1,0); retained()
offer(13,1032,4); Client.ContextDepth=2; refresh(-1,-1,0); retained()
offer(13,1032,4); card.m_Enabled=false; refresh(-1,-1,0); retained()
offer(13,1032,4); lobby=true; refresh(-1,-1,0); retained()
offer(13,1032,4); takeover='other'; refresh(-1,-1,0); assert(not loaded and current=='other' and hud==0)
-- Reopening the market view of a visible card is not a new offer. It may
-- raise the existing window but cannot consume a pending lesson or change maps.
if RacingTutorial then
  RacingTutorial.previewRow = 277
  NotificationHandler.zonePlaying = true
end
offer(13,1032,4)
assert(card.dockOfferId==1032 and packets=='')
if RacingTutorial then
  assert(not RacingTutorial.previewRow and raised==1)
  RacingTutorial.previewRow = 278
end
card:Show()
id = 1034
card:Show(card.MODE_SHOW_FROM_MARKETPLACE)
assert(card.dockOfferId==1032 and packets=='' and Client.ContextDepth==1)
if RacingTutorial then
  assert(RacingTutorial.previewRow==278 and raised==2 and NotificationHandler.zonePlaying)
  NotificationHandler.zonePlaying = false
end
card:Hide()
assert(packets=='CX' and not loaded)
offer(13,1033,4)
card:Hide(2,true)
card:Hide(2,true)
assert(packets=='G' and go==1 and not card.visible and not loaded)
-- Push the exact same invalidation into the very first callback of the X/Go animation.
offer(13,1033,4); nested=true; card:Hide(0); assert(loaded and closed==1 and hud==0)
card:Hide(); assert(not loaded and closed==2 and decline==1 and go==0 and hud==1)
assert(packets=='XCX')
offer(13,1034,4); nested=true; card:Hide(1); retained()
card:Hide(2,true); assert(not loaded and go==1 and decline==0 and closed==0 and hud==0)
assert(packets=='G')

-- A moving prize can enter the pointer after X or Go, before the flyout
-- finishes. Run the client's real tooltip show/hide callbacks on that stack.
local shown, releases = false, 0
MessageWindow, UpdateList, ToolTipInvoker = {}, {}, {}
Window.Find = function() return {Show=function() shown=true end, Hide=function() shown=false end} end
GfxCtrl = {Find=function() return {Invoke=noop} end}
TooltipConnect = {Disconnect=function() releases=releases+1 end}
Context.mList = {}
function Context:Push(name)
  Client.ContextDepth=Client.ContextDepth+1
  self.mList[Client.ContextDepth]={Name=name}
  current=name
end
function Context:Pop()
  assert(Client.ContextDepth>0)
  Client.ContextDepth=Client.ContextDepth-1
  current=Client.ContextDepth>0 and self.mList[Client.ContextDepth].Name or nil
end
local function hover(token)
  ToolTipHandler.boolShow=true
  ToolTipInvoker.tooltipData={hashKey=token}
  ToolTipHandler:InvokeShowToolTip(ToolTipInvoker.tooltipData)
  assert(shown and UpdateList.ToolTipTimer and Client.ContextDepth==2)
end
offer(13,1033,4); card:Hide(0); hover('hat')
card:Hide()
assert(not shown and not UpdateList.ToolTipTimer and releases==1 and Client.ContextDepth==0)
assert(hud==1 and decline==1 and go==0)
offer(13,1034,4); hover('shirt'); refresh(13,1034,4); card:Hide(1)
assert(shown and UpdateList.ToolTipTimer and releases==1 and Client.ContextDepth==2)
card:Hide(2,true)
assert(not shown and not UpdateList.ToolTipTimer and releases==2 and Client.ContextDepth==0)
assert(hud==0 and go==1 and decline==0)
-- A late duplicate close of an invisible card cannot dismiss the new owner's hover.
Context:Push('chooser'); hover('chooser prize'); card:Hide()
assert(shown and UpdateList.ToolTipTimer and releases==2 and Client.ContextDepth==2)
assert(packets=='G')
