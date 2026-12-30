-- Exercise the client's Garage, vehicle filters, browser and navigation rebuilds.
local available, filter, shown, disabled, selected, expanded
local function noop() end
local function size() return 800, 600 end
local movie = { Reset = function() disabled, selected = {}, nil end }
function movie:Invoke(action, id, value)
  if action == 'DisableNavigationButton' then disabled[id] = value == 1 end
  if action == 'SelectButton' then selected = id end
  if action == 'AddVehicle' then shown = id end
end
Window = { GetCanvasSize = size, Find = function() return { GetSize = size, SetPosition = noop, Show = noop } end }
GfxCtrl = { Find = function() return movie end }
Ui = { GetString = tostring, GetName = tostring, IsChinaEnvironment = function() return false end,
       SetCameraOffset2D = noop, TriggerFirstTimeEvent = noop, GetUserOptionsValue = noop,
       GetActiveVehicleLoadout = function() return -1 end, LeaveMiniGameOrEncounter = noop }
Context, GameDock = { Clear = noop }, { Hide = noop, SetState = noop }
NonModalContext, HUD = { AddContext = noop, RemoveContext = noop }, { hideMinigame = noop, showMain = noop }
StyleCardHandler, MiniGameStatusHandler, MiniGameHandler = {}, {}, { GetMinigameType = noop }
EquipmentModes = {}
EquipmentHandler = { Connect = noop, Disconnect = noop, Show = noop, Hide = noop, SetMode = noop,
                     Conceal = noop, Reveal = noop }
BrowserHandler = { Connect = noop, Disconnect = noop, Hide = noop, OnResize = noop, Reveal = noop,
    Show = function(_, browser, title) shown = nil; browser:Populate('vehicles'); assert(title == VehicleGarage.NavigationLabels[filter - 7]) end,
    ExpandBrowser = function() expanded = true end, CompressBrowser = function() expanded = false end }
EquipScreen = { SetVehicleTypeFilter = function(value) filter = value end }
DS_VEHICLE_LOADOUT_LIST, DS_VEHICLE_CURRENTLY_EQUIPPED, DataSources = 1, 2, {1, 2}
local rows = { EnableScriptEvents = noop, DisableScriptEvents = noop,
    GetRowCount = function() return available[filter] and 1 or 0 end,
    GetData = function() return available[filter] end }
DsTable = { Find = function() return rows end }
loadUI()
local g = VehicleGarage
for _, handler in ipairs({ NavigationHandler, VehicleBrowser }) do
  handler.Connect, handler.Disconnect = noop, noop
end
NavigationHandler.Hide = noop
for _, cars in ipairs({ {[10]='Ripper'}, {[9]='Racer'}, {[9]='Racer', [10]='Ripper'}, {} }) do
  available, shown = cars, nil
  g:Start()
  assert(selected == 1 and not expanded and shown == (cars[9] or cars[10]))
  for _, tab in ipairs({2, 3, 2}) do
    local car = cars[tab + 7]
    local before, prior, wasOpen = shown, selected, expanded
    assert((not disabled[tab]) == (car ~= nil))
    g:NavigationOnUserEvent('SwitchTo', tostring(tab))
    if car then
      assert(expanded and shown == car and selected == tab and filter == tab + 7)
    else
      assert(shown == before and selected == prior and expanded == wasOpen)
    end
    local active = selected
    g:OnResize()
    g:Reveal()
    assert(selected == active and (not disabled[tab]) == (car ~= nil))
    if car then assert(shown == car and filter == tab + 7) end
  end
  g:NavigationOnUserEvent('SwitchTo', '1')
  assert(not expanded and selected == 1)
  g:End()
end
