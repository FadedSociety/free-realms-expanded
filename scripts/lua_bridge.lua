-- JSON bridge appended to UI/ScriptsBase.bin by scripts/lua_probe_overlay.py.
-- The harness writes one command object per line to <run>/lua-bridge-commands.jsonl;
-- the client runs in <run>/client, so the paths are relative to its working directory.
-- Answers are appended to <run>/lua-bridge-state.jsonl with the command's own id.
-- Commands include state, click (dialog/radial/housing), chat, interact, minimap. Unknown commands
-- return an error line. Every command and hook is pcall'd: bad input must not
-- stop the client UI. See notes/Autopilot/T857.md for the client evidence.

if rawget(_G, "__luaBridgeInstalled") then
  return
end
__luaBridgeInstalled = 1

local COMMAND_FILE = "../lua-bridge-commands.jsonl"
local RESULT_FILE = "../lua-bridge-state.jsonl"
local POLL_FRAMES = 15
local MAX_POLL_BYTES = 262144
local MAX_LINE_BYTES = 65536
local MAX_COMMANDS_PER_POLL = 64
local MAX_ROWS = 8
local MAX_WINDOWS = 24

local frames = 0
local readOffset = 0
local pending = ""
local answered = {}
local dialogText = nil
local dialogRows = {}
local radial = { shown = false, buttons = {} }
local housing = { shown = false, buttons = {} }

local function text(value)
  if value == nil then
    return nil
  end
  local ok, rendered = pcall(tostring, value)
  if not ok then
    return nil
  end
  return rendered
end

local function utf8Char(cp)
  if cp < 0x80 then
    return string.char(cp)
  end
  if cp < 0x800 then
    return string.char(0xC0 + math.floor(cp / 0x40), 0x80 + cp % 0x40)
  end
  if cp < 0x10000 then
    return string.char(0xE0 + math.floor(cp / 0x1000),
      0x80 + math.floor(cp / 0x40) % 0x40, 0x80 + cp % 0x40)
  end
  return string.char(0xF0 + math.floor(cp / 0x40000),
    0x80 + math.floor(cp / 0x1000) % 0x40,
    0x80 + math.floor(cp / 0x40) % 0x40, 0x80 + cp % 0x40)
end

local function jsonDecode(source)
  local pos = 1

  local function fail(what)
    error(string.format("json %s at byte %d", what, pos), 0)
  end

  local function skip()
    while true do
      local c = string.sub(source, pos, pos)
      if c == " " or c == "\t" or c == "\n" or c == "\r" then
        pos = pos + 1
      else
        return
      end
    end
  end

  local parseValue

  local function parseString()
    pos = pos + 1
    local out = {}
    while true do
      local c = string.sub(source, pos, pos)
      if c == "" then
        fail("unterminated string")
      elseif c == '"' then
        pos = pos + 1
        return table.concat(out)
      elseif c == "\\" then
        local escape = string.sub(source, pos + 1, pos + 1)
        pos = pos + 2
        if escape == '"' or escape == "\\" or escape == "/" then
          out[#out + 1] = escape
        elseif escape == "b" then
          out[#out + 1] = "\b"
        elseif escape == "f" then
          out[#out + 1] = "\f"
        elseif escape == "n" then
          out[#out + 1] = "\n"
        elseif escape == "r" then
          out[#out + 1] = "\r"
        elseif escape == "t" then
          out[#out + 1] = "\t"
        elseif escape == "u" then
          local cp = tonumber(string.sub(source, pos, pos + 3), 16)
          if not cp then
            fail("bad unicode escape")
          end
          pos = pos + 4
          if cp >= 0xD800 and cp <= 0xDBFF then
            if string.sub(source, pos, pos + 1) ~= "\\u" then
              fail("unpaired surrogate")
            end
            local low = tonumber(string.sub(source, pos + 2, pos + 5), 16)
            if not low or low < 0xDC00 or low > 0xDFFF then
              fail("bad surrogate pair")
            end
            pos = pos + 6
            cp = 0x10000 + (cp - 0xD800) * 0x400 + (low - 0xDC00)
          elseif cp >= 0xDC00 and cp <= 0xDFFF then
            fail("unpaired surrogate")
          end
          out[#out + 1] = utf8Char(cp)
        else
          fail("bad escape")
        end
      elseif string.byte(c) < 0x20 then
        fail("control byte in string")
      else
        out[#out + 1] = c
        pos = pos + 1
      end
    end
  end

  local function parseNumber()
    local literal = string.match(string.sub(source, pos), "^-?%d+%.?%d*[eE]?[+-]?%d*")
    if not literal then
      fail("unexpected token")
    end
    local number = tonumber(literal)
    if not number then
      fail("bad number")
    end
    pos = pos + #literal
    return number
  end

  local function parseTable(isObject)
    local result = {}
    pos = pos + 1
    skip()
    if string.sub(source, pos, pos) == (isObject and "}" or "]") then
      pos = pos + 1
      return result
    end
    while true do
      skip()
      local key
      if isObject then
        if string.sub(source, pos, pos) ~= '"' then
          fail("object key")
        end
        key = parseString()
        skip()
        if string.sub(source, pos, pos) ~= ":" then
          fail("object colon")
        end
        pos = pos + 1
        skip()
      end
      local value = parseValue()
      if isObject then
        result[key] = value
      else
        result[#result + 1] = value
      end
      skip()
      local c = string.sub(source, pos, pos)
      if c == (isObject and "}" or "]") then
        pos = pos + 1
        return result
      elseif c ~= "," then
        fail("table separator")
      end
      pos = pos + 1
      skip()
    end
  end

  parseValue = function()
    skip()
    local c = string.sub(source, pos, pos)
    if c == "{" then
      return parseTable(true)
    elseif c == "[" then
      return parseTable(false)
    elseif c == '"' then
      return parseString()
    elseif string.sub(source, pos, pos + 3) == "true" then
      pos = pos + 4
      return true
    elseif string.sub(source, pos, pos + 4) == "false" then
      pos = pos + 5
      return false
    elseif string.sub(source, pos, pos + 3) == "null" then
      pos = pos + 4
      return nil
    end
    return parseNumber()
  end

  local value = parseValue()
  skip()
  if pos <= #source then
    fail("trailing data")
  end
  return value
end

local function jsonString(value)
  local escaped = string.gsub(value, '[%c"\\]', function(c)
    if c == '"' then
      return '\\"'
    elseif c == "\\" then
      return "\\\\"
    elseif c == "\n" then
      return "\\n"
    elseif c == "\r" then
      return "\\r"
    elseif c == "\t" then
      return "\\t"
    end
    return string.format("\\u%04x", string.byte(c))
  end)
  return '"' .. escaped .. '"'
end

local encodeValue

local function isArray(value)
  local count = 0
  for key in pairs(value) do
    if type(key) ~= "number" or key % 1 ~= 0 or key < 1 then
      return false
    end
    count = count + 1
  end
  for i = 1, count do
    if value[i] == nil then
      return false
    end
  end
  return true
end

local function encodeTable(value)
  local parts = {}
  if isArray(value) then
    for i = 1, #value do
      parts[i] = encodeValue(value[i])
    end
    return "[" .. table.concat(parts, ",") .. "]"
  end
  local keys = {}
  for key in pairs(value) do
    if type(key) == "string" then
      keys[#keys + 1] = key
    end
  end
  table.sort(keys)
  for i = 1, #keys do
    parts[i] = jsonString(keys[i]) .. ":" .. encodeValue(value[keys[i]])
  end
  return "{" .. table.concat(parts, ",") .. "}"
end

encodeValue = function(value)
  local kind = type(value)
  if value == nil then
    return "null"
  elseif kind == "boolean" then
    return value and "true" or "false"
  elseif kind == "number" then
    if value ~= value or value == math.huge or value == -math.huge then
      return "null"
    elseif value % 1 == 0 and math.abs(value) < 1e15 then
      return string.format("%.0f", value)
    end
    return string.format("%.9g", value)
  elseif kind == "string" then
    return jsonString(value)
  elseif kind == "table" then
    return encodeTable(value)
  end
  return "null"
end

local function writeResult(result)
  local ok, line = pcall(encodeValue, result)
  if not ok or type(line) ~= "string" then
    line = '{"error":"result encode failed","ok":false}'
  end
  local opened, file = pcall(io.open, RESULT_FILE, "ab")
  if not opened or not file then
    return
  end
  pcall(function()
    file:write(line, "\n")
    file:flush()
  end)
  pcall(file.close, file)
end

local function loadAnswered()
  local opened, file = pcall(io.open, RESULT_FILE, "rb")
  if not opened or not file then
    return
  end
  local data = file:read("*a") or ""
  file:close()
  for line in string.gmatch(data, "[^\n]+") do
    local ok, record = pcall(jsonDecode, line)
    if ok and type(record) == "table" and record.id ~= nil then
      local id = text(record.id)
      if id then
        answered[id] = true
      end
    end
  end
end

local function installDialog()
  local handler = rawget(_G, "DialogHandler")
  if type(handler) ~= "table" then
    return false
  end
  local setText = rawget(handler, "SetDialogText")
  if type(setText) == "function" then
    rawset(handler, "SetDialogText", function(...)
      local args = { ... }
      dialogText = text(args[2])
      dialogRows = {}
      return setText(unpack(args, 1, select("#", ...)))
    end)
  end
  local setChoice = rawget(handler, "SetChoiceText")
  if type(setChoice) == "function" then
    rawset(handler, "SetChoiceText", function(...)
      local args = { ... }
      local index = tonumber(args[2])
      if index == nil then
        index = #dialogRows
      end
      if #dialogRows < MAX_ROWS then
        dialogRows[#dialogRows + 1] = { index = index, text = text(args[3]) or "" }
      end
      return setChoice(unpack(args, 1, select("#", ...)))
    end)
  end
  return true
end

local function installMenu(name, store)
  local menu = rawget(_G, name)
  if type(menu) ~= "table" then
    return false
  end
  local function wrap(key, make)
    local original = rawget(menu, key)
    if type(original) == "function" then
      rawset(menu, key, make(original))
    end
  end
  wrap("setButtonCount", function(original)
    return function(...)
      store.buttons = {}
      return original(...)
    end
  end)
  wrap("setButton", function(original)
    return function(self, index, icon, label, event, ...)
      if #store.buttons < MAX_ROWS then
        store.buttons[#store.buttons + 1] = {
          index = tonumber(index),
          text = text(label) or "",
          event = tonumber(event),
        }
      end
      return original(self, index, icon, label, event, ...)
    end
  end)
  wrap("onPopup", function(original)
    return function(...)
      store.shown = true
      return original(...)
    end
  end)
  wrap("hide", function(original)
    return function(...)
      store.shown = false
      return original(...)
    end
  end)
  store.shown = menu.isShown == true
  return true
end

local function openWindows()
  local names = {}
  local seen = {}
  local function add(name)
    if type(name) ~= "string" or name == "" or seen[name] or #names >= MAX_WINDOWS then
      return
    end
    seen[name] = true
    names[#names + 1] = name
  end
  for name, value in pairs(_G) do
    if type(name) == "string" and type(value) == "table" and value ~= _G then
      local shown = rawget(value, "isShown") == true or rawget(value, "isShown") == 1
        or rawget(value, "isVisible") == true or rawget(value, "visible") == true
        or rawget(value, "active") == true
      if shown then
        add(rawget(value, "wndName") or rawget(value, "windowName")
          or rawget(value, "WindowName") or name)
      end
    end
  end
  local windows = rawget(_G, "UIWindow")
  if type(windows) == "table" and type(rawget(windows, "openedWindows")) == "table" then
    for name in pairs(rawget(windows, "openedWindows")) do
      add(name)
    end
  end
  table.sort(names)
  return names
end

local function buildState()
  local state = {}
  local ui = rawget(_G, "Ui")
  if type(ui) == "table" then
    -- The Atlas can open from a stone even when the hotkey and toolbar are locked.
    -- Read the same flags as MiniMap:Configure and HotKeyEvents:ToggleAtlas.
    local nav = {
      atlas = HotKeyEvents and HotKeyEvents.enableAtlas,
      hotkeys = HotKeyEvents and HotKeyEvents.enableAll,
      minigame = HUD and HUD.inMiniGame,
      startingZone = HUD and HUD.isInStartingZone,
      tutorial = Tutorial and Tutorial.inTutorial,
      housing = Housing and Housing.isInInstance,
      gameType = MiniGameStatusHandler and MiniGameStatusHandler.currentMiniGameType,
    }
    for _, name in ipairs({ "IsInInstance", "IsInCombat", "IsInOverworldCombat", "IsInHub", "IsInSnowballFight" }) do
      if type(ui[name]) == "function" then
        local ok, value = pcall(ui[name])
        if ok then nav[name] = value end
      end
    end
    if next(nav) then state.navigation = nav end
    if type(ui.GetAtlasName) == "function" then
      local ok, zone = pcall(ui.GetAtlasName)
      if ok and type(zone) == "string" and zone ~= "" then
        state.zone = zone
      end
    end
    if type(ui.GetPlayerLoc) == "function" then
      local ok, x, y, z = pcall(ui.GetPlayerLoc)
      if ok and tonumber(x) and tonumber(y) and tonumber(z) then
        state.position = { tonumber(x), tonumber(y), tonumber(z) }
      end
    end
    if type(ui.GetPlayerHeading) == "function" then
      local ok, heading = pcall(ui.GetPlayerHeading)
      if ok and tonumber(heading) then
        state.heading = tonumber(heading)
      end
    end
  end

  local tables = rawget(_G, "DsTable")
  if type(tables) == "table" and type(tables.Find) == "function" then
    local ok, data = pcall(tables.Find, "BaseClient.ClosestInteractionTargetData")
    if ok and data then
      local found, name = pcall(function()
        return data:GetData(0, 0)
      end)
      name = found and text(name) or nil
      if name and name ~= "" and name ~= "-1" then
        state.closest = name
      end
    end
    -- The boss bar's rows (BossesDataSource 00a79eb0: 0 guid, 1 name, 2 health, 3 max).
    local okBoss, bosses = pcall(tables.Find, "BaseClient.Bosses")
    if okBoss and bosses then
      local okCount, count = pcall(function() return bosses:GetRowCount() end)
      if okCount and tonumber(count) and tonumber(count) > 0 then
        local rows = {}
        for row = 0, math.min(tonumber(count), 4) - 1 do
          local cells = {}
          for col = 0, 5 do
            local okCell, value = pcall(function() return bosses:GetData(row, col) end)
            cells[col + 1] = okCell and text(value) or "?"
          end
          rows[#rows + 1] = table.concat(cells, "|")
        end
        state.bosses = rows
      end
    end
    -- A67: the achievements window's rows (AchievementsDSColumn: 0 id, 1 title, 4 finished,
    -- 5 complete, 8 icon, 9 trophy, 12 points, 14 category), summed, plus the first done rows.
    local okAch, achievements = pcall(tables.Find, "BaseClient.Achievements")
    if okAch and achievements then
      local okCount, count = pcall(function() return achievements:GetRowCount() end)
      if okCount and tonumber(count) and tonumber(count) > 0 then
        local sum = { rows = tonumber(count), complete = 0, no_icon = 0, no_category = 0, done = {} }
        for row = 0, tonumber(count) - 1 do
          local function cell(col)
            local okCell, value = pcall(function() return achievements:GetData(row, col) end)
            return okCell and text(value) or "?"
          end
          local complete = tonumber(cell(5))
          if complete and complete >= 1 then
            sum.complete = sum.complete + 1
            if #sum.done < 6 then
              sum.done[#sum.done + 1] = table.concat({ cell(1), cell(4), cell(8), cell(9), cell(12), cell(14) }, "|")
            end
          end
          if cell(8) == "0" then sum.no_icon = sum.no_icon + 1 end
          if cell(14) == "0" then sum.no_category = sum.no_category + 1 end
        end
        state.achievements = sum
      end
    end
  end

  local target = rawget(_G, "Target")
  if type(target) == "table" then
    local shown = target.isShown == true
    local guid = text(target.lastTarget)
    if shown or (guid and guid ~= "" and guid ~= " ") then
      state.target = { shown = shown }
      if guid and guid ~= "" and guid ~= " " then
        state.target.guid = guid
      end
    end
  end

  local dialog = rawget(_G, "DialogHandler")
  if type(dialog) == "table" then
    local shown = dialog.isDialogShown == true
    if shown or dialogText or #dialogRows > 0 then
      local record = { shown = shown }
      if dialogText then
        record.text = dialogText
      end
      if #dialogRows > 0 then
        local rows = {}
        for i = 1, #dialogRows do
          rows[i] = { index = dialogRows[i].index, text = dialogRows[i].text }
        end
        record.rows = rows
      end
      state.dialog = record
    end
  end

  local function menuState(name, store)
    local menu = rawget(_G, name)
    local shown = store.shown or (type(menu) == "table" and menu.isShown == true)
    if not shown and #store.buttons == 0 then
      return nil
    end
    local record = { shown = shown }
    if #store.buttons > 0 then
      local buttons = {}
      for i = 1, #store.buttons do
        buttons[i] = {
          index = store.buttons[i].index,
          text = store.buttons[i].text,
          event = store.buttons[i].event,
        }
      end
      record.buttons = buttons
    end
    return record
  end

  state.radial = menuState("radialMenu", radial)
  state.housing = menuState("HousingRadialMenu", housing)
  local windows = openWindows()
  if #windows > 0 then
    state.windows = windows
  end
  -- Read the same row as MinigameStartScreen:ParseMinigameStartData. The
  -- data source can retain the previous offer after the window closes.
  for _, window in ipairs(windows) do
    if window == "Main.wndMinigameStartScreen" then
      local ok, offer = pcall(function()
        local ds = tables.Find("BaseClient.MiniGame")
        return {
          name = text(ds:GetData(0, 0)),
          icon = tonumber(ds:GetData(0, 1)),
          difficulty = tonumber(ds:GetData(0, 3)),
          gameType = tonumber(ds:GetData(0, 4)),
          profileType = tonumber(ds:GetData(0, 8)),
          gameId = tonumber(ds:GetData(0, 11)),
        }
      end)
      if ok then state.offer = offer end
      break
    end
  end
  return state
end

local function findRow(rows, command, label)
  local wanted = tonumber(command.index)
  if wanted ~= nil then
    for i = 1, #rows do
      if rows[i].index == wanted then
        return rows[i]
      end
    end
    error(string.format("no %s row with index %d", label, wanted), 0)
  end
  if type(command.text) ~= "string" or command.text == "" then
    error(string.format("click %s needs text or index", label), 0)
  end
  local wantedText = string.lower(command.text)
  local insensitive, matches = nil, {}
  for i = 1, #rows do
    local rowText = string.lower(rows[i].text or "")
    if rows[i].text == command.text then
      return rows[i]
    elseif rowText == wantedText and insensitive == nil then
      insensitive = rows[i]
    elseif string.find(rowText, wantedText, 1, true) then
      matches[#matches + 1] = rows[i]
    end
  end
  if insensitive then
    return insensitive
  end
  if #matches == 1 then
    return matches[1]
  end
  if #matches > 1 then
    local labels = {}
    for i = 1, math.min(#matches, 5) do
      labels[#labels + 1] = matches[i].text
    end
    error(string.format("ambiguous %s text %q matches: %s", label, command.text,
      table.concat(labels, ", ")), 0)
  end
  error(string.format("no %s row matches %q", label, command.text), 0)
end

local function clickMenu(menuName, store, command)
  local menu = rawget(_G, menuName .. "Menu")
  if type(menu) ~= "table" or (menu.isShown ~= true and not store.shown) then
    error(menuName .. " menu is not shown", 0)
  end
  local row = findRow(store.buttons, command, menuName)
  if row.event == nil then
    error(string.format("%s row %q has no event id", menuName, row.text), 0)
  end
  local ui = rawget(_G, "Ui")
  if type(rawget(menu, "OnUserEvent")) == "function" then
    rawget(menu, "OnUserEvent")("radialMenuClick", row.event)
  elseif type(ui) == "table" and type(ui.RadialMenuClicked) == "function" then
    ui.RadialMenuClicked(row.event)
  else
    error("no radial menu click handler is loaded", 0)
  end
  return { ok = true, target = menuName, index = row.index, text = row.text, event = row.event }
end

local function runCommand(command)
  local name = command.cmd
  if name == "state" then
    local state = buildState()
    state.ok = true
    return state
  elseif name == "click" then
    local target = command.target or "dialog"
    if target == "dialog" then
      local handler = rawget(_G, "DialogHandler")
      if type(handler) ~= "table" or handler.isDialogShown ~= true then
        error("no dialog is shown", 0)
      end
      local row = findRow(dialogRows, command, "dialog")
      if type(handler.SelectOption) ~= "function" then
        error("DialogHandler:SelectOption is unavailable", 0)
      end
      handler:SelectOption(row.index)
      return { ok = true, target = "dialog", index = row.index, text = row.text }
    elseif target == "radial" then
      local handled = clickMenu("radial", radial, command)
      handled.target = "radial"
      return handled
    elseif target == "housing" then
      local handled = clickMenu("HousingRadial", housing, command)
      handled.target = "housing"
      return handled
    end
    error("unknown click target: " .. tostring(target), 0)
  elseif name == "chat" then
    if type(command.text) ~= "string" or command.text == "" or #command.text > 1000 then
      error("chat needs a text of 1 to 1000 bytes", 0)
    end
    local ui = rawget(_G, "Ui")
    if type(ui) ~= "table" or type(ui.ProcessChatCommand) ~= "function" then
      error("Ui.ProcessChatCommand is unavailable", 0)
    end
    ui.ProcessChatCommand(command.text)
    return { ok = true, text = command.text }
  elseif name == "interact" then
    local ui = rawget(_G, "Ui")
    if type(ui) ~= "table" or type(ui.DoClosestInteraction) ~= "function" then
      error("Ui.DoClosestInteraction is unavailable", 0)
    end
    ui.DoClosestInteraction()
    return { ok = true }
  elseif name == "minimap" then
    -- Match the movie's current view, not the user's saved preferences. The same
    -- setCurrentZoom call is used by MiniMap:Configure when the HUD first opens.
    local zoom = command.zoom
    if type(zoom) ~= "number" or not (zoom >= 75 and zoom <= 300) then
      error("minimap zoom must be 75 to 300", 0)
    end
    local movie = MiniMap and GfxCtrl.Find(MiniMap.miniMap)
    if not movie then
      error("minimap is unavailable", 0)
    end
    local previous = tonumber(Ui.GetUserOptionsValue("MinimapOptions", "Zoom", 300))
    movie:Invoke("setCurrentZoom", zoom)
    return { ok = true, previous = previous }
  elseif name == "exitbar" then
    -- The minigame title bar (the HUD X's Leave bar): where its window sits, and, with press, its
    -- Leave action (MinigameTitleBar:ExitGame, which ends in Ui.QuitMiniGame).
    local bar = rawget(_G, "MinigameTitleBar")
    if type(bar) ~= "table" or type(bar.GetWindow) ~= "function" then
      error("MinigameTitleBar is unavailable", 0)
    end
    local window = bar.GetWindow()
    local result = { ok = true, visible = bar.visible == true }
    pcall(function() result.x, result.y = window:GetPosition() end)
    pcall(function() result.w, result.h = window:GetSize() end)
    pcall(function() result.canvas_w, result.canvas_h = rawget(_G, "Window").GetCanvasSize() end)
    if command.press == true then
      bar:ExitGame()
      result.pressed = true
    end
    -- L960: the minigame handler's own quit (the encounter "QuitGame" event's target).
    if command.handler == true then
      local handler = rawget(_G, "MiniGameHandler")
      if type(handler) ~= "table" or type(handler.QuitGame) ~= "function" then
        error("MiniGameHandler:QuitGame is unavailable", 0)
      end
      handler:QuitGame()
      result.handler_quit = true
    end
    return result
  elseif name == "marketplace" then
    -- Read the movie's inputs, not its setters: rebuilding the tree selects
    -- categories, and ParseDs itself writes a global row counter.
    local market = MarketplaceHandler
    local coin = market.displayMode == MarketplaceEnum.COIN_STORE
    local handler = coin and CoinStoreHandler or StoreHandler
    local function controls(source)
      local ds = DsTable.Find(source)
      if not ds then return { source = source, missing = true } end
      local result = { source = source, count = ds:GetRowCount(), columns = ds:GetColumnCount() }
      local rows, size = {}, 0
      for i = 0, math.min(result.count, 32) - 1 do
        local ok, row = pcall(DataSourceMethods.SerializeRow, DataSourceMethods, ds, i,
                              ItemDisplay.keyvalDelim, ItemDisplay.propDelim)
        if not ok then
          result.error = text(row)
          break
        end
        size = size + #row
        if size > 8192 then break end
        rows[#rows + 1] = row
      end
      result.data = table.concat(rows, ItemDisplay.itemDelim)
      result.truncated = #rows < result.count
      return result
    end
    local result = {
      ok = true, shown = market.boolIsShown, mode = market.displayMode,
      sorts = controls(market.dsSortOptions), activeSort = controls(market.dsSortState),
      filters = controls(market.dsFilters), activeFilters = controls(handler.dsFilterState or market.dsFilterState),
      categories = {}, rows = {},
    }
    if not market.boolIsShown or not (coin or market.displayMode == MarketplaceEnum.STORE
                                      or market.displayMode == MarketplaceEnum.STORE_SC) then
      return result
    end
    result.category = coin and handler.curSelectedCategory or market.curCatId
    for entry in (coin and handler.treeData or market.treeData):gmatch("(.-)~~") do
      if #result.categories >= 256 then
        result.moreCategories = true
        break
      end
      result.categories[#result.categories + 1] = {
        id = entry:match("catId~([^|]+)"), name = entry:match("catText~([^|]+)"),
        parent = entry:match("parentCatId~([^|]+)"), count = tonumber(entry:match("itemCount~(%d+)")),
      }
    end
    result.source = coin and handler.currentViewDs or handler:GetCurrentViewDatasourceString()
    local ds = DsTable.Find(result.source)
    if ds then
      result.count = ds:GetRowCount()
      result.offset = math.max(tonumber(handler.curOffset) or 0, 0)
      local limit = math.min(tonumber(handler.curRowCount) or 0, 24)
      local fields = coin and {0, 2, 21, 23} or {0, 2, 3, 5, 9, 10, 19, 20, 28, 29, 30, 31}
      for row = result.offset, math.min(result.offset + limit, result.count) - 1 do
        local item = {}
        for _, col in ipairs(fields) do
          if col < ds:GetColumnCount() then
            item[ds:GetColumnName(col)] = text(ds:GetData(row, col))
          end
        end
        result.rows[#result.rows + 1] = item
      end
    end
    return result
  elseif name == "merchant" then
    -- Read the same shelf as NpcMerchantV2:SetDataInSwfByIndex. The data source
    -- can outlive the window or its Buy tab, so don't report cached stock then.
    local window = rawget(_G, "NpcMerchantV2")
    if not window or not window.visible or window.mode ~= "CoinStore" then
      error("open the coin merchant's Buy tab first", 0)
    end
    local columns = MerchantSell_DS
    local ds = columns:GetDS()
    if not ds then
      error("coin merchant inventory is unavailable", 0)
    end
    local first = command.offset or 0
    local total = ds:GetRowCount()
    if type(first) ~= "number" or first % 1 ~= 0 or first < 0 or first > total then
      error("offset must be a row number from 0 to " .. total, 0)
    end
    local result = { ok = true, total = total, rows = {} }
    local stop = math.min(first + 32, total)
    for i = first, stop - 1 do
      local description = ds:GetData(i, columns.Description)
      result.rows[#result.rows + 1] = {
        index = i,
        item = tonumber(ds:GetData(i, columns.ItemID)),
        icon = tonumber(ds:GetData(i, columns.IconID)),
        name = tostring(ds:GetData(i, columns.Name)),
        description = tostring(description),
        descriptionType = type(description),
        price = tonumber(ds:GetData(i, columns.Price)),
        memberPrice = tonumber(ds:GetData(i, columns.MemberPurchasePrice)),
        membersOnly = tonumber(ds:GetData(i, columns.MembersOnly)),
      }
    end
    if stop < total then
      result.nextOffset = stop
    end
    return result
  elseif name == "games" then
    -- The Games window as the client Lua sees it: the category tiles (`Activities.Ref.Categories`)
    -- and, with category, that tile's rows (`Activities.Category<id>`, columns `Activities_col`:
    -- join = CanPlayerJoin, 0 greys Play).
    -- A nil art name shows as "<nil>"; it is what MinigameDetail's ImageLoader turns into
    -- img://undefined. open = true then shows the window or that category's detail pane.
    local dsTable = rawget(_G, "DsTable")
    if type(dsTable) ~= "table" or type(dsTable.Find) ~= "function" then
      error("DsTable is unavailable", 0)
    end
    local function cell(ds, row, col)
      local value = ds:GetData(row, col)
      if value == nil then
        return "<nil>"
      end
      return value
    end
    local result = { ok = true, tiles = {}, rows = {} }
    local tiles = dsTable.Find("Activities.Ref.Categories")
    if tiles then
      for i = 0, math.min(tiles:GetRowCount(), 60) - 1 do
        result.tiles[#result.tiles + 1] = { id = cell(tiles, i, 0), thumbnail = cell(tiles, i, 3), chest = cell(tiles, i, 4) }
      end
    end
    local category = tonumber(command.category)
    if category then
      local rows = dsTable.Find("Activities.Category" .. tostring(category))
      if rows then
        for i = 0, math.min(rows:GetRowCount(), 60) - 1 do
          result.rows[#result.rows + 1] = {
            id = cell(rows, i, 0),
            join = cell(rows, i, 8),
            members = cell(rows, i, 14),
            detail = cell(rows, i, 15),
            thumbnail = cell(rows, i, 16),
            chest = cell(rows, i, 18),
          }
        end
      end
    end
    if command.open == true then
      if category then
        rawget(_G, "MinigameDetail"):Show(category)
      else
        rawget(_G, "BrowserV2"):ShowGames()
      end
      result.opened = category or "games"
    end
    return result
  elseif name == "key" or name == "move" then
    error("unsupported: the client Lua cannot inject keys or movement; use interact, click or chat", 0)
  end
  error("unknown command: " .. tostring(name), 0)
end

local function dispatchLine(line)
  if line:match("^%s*$") then
    return
  end
  local parsed, command = pcall(jsonDecode, line)
  if not parsed then
    writeResult({ ok = false, error = "invalid json: " .. (text(command) or "?") })
    return
  end
  if type(command) ~= "table" then
    writeResult({ ok = false, error = "command must be a json object" })
    return
  end
  if type(command.id) ~= "string" and type(command.id) ~= "number" then
    writeResult({ ok = false, error = "command id must be a string or number" })
    return
  end
  local id = text(command.id)
  if id and answered[id] then
    return
  end
  local ran, result = pcall(runCommand, command)
  if not ran then
    result = { ok = false, error = text(result) or "command failed" }
  end
  if type(result) ~= "table" then
    result = { ok = false, error = "command produced no result" }
  end
  result.id = command.id
  result.cmd = command.cmd
  if id then
    answered[id] = true
  end
  writeResult(result)
end

local function poll()
  -- Binary mode: offsets are file bytes, so a hand-written CRLF command file cannot
  -- shift the read cursor the way text-mode translation would.
  local opened, file = pcall(io.open, COMMAND_FILE, "rb")
  if not opened or not file then
    return
  end
  local size = file:seek("end")
  if not size or size < readOffset then
    readOffset = 0
    pending = ""
  end
  file:seek("set", readOffset)
  local chunk = file:read(MAX_POLL_BYTES) or ""
  file:close()
  -- The offset is past every byte read; an unprocessed tail lives in `pending`
  -- and must not be read again. A capped poll leaves complete lines in `pending`
  -- and the next call processes them even when no new bytes arrive.
  readOffset = readOffset + #chunk
  if chunk == "" and pending == "" then
    return
  end
  local buffered = pending .. chunk
  local start = 1
  local commands = 0
  while commands < MAX_COMMANDS_PER_POLL do
    local newline = string.find(buffered, "\n", start, true)
    if not newline then
      break
    end
    local line = string.sub(buffered, start, newline - 1)
    if string.sub(line, -1) == "\r" then
      line = string.sub(line, 1, -2)
    end
    start = newline + 1
    commands = commands + 1
    if #line > MAX_LINE_BYTES then
      writeResult({ ok = false, error = "command line exceeds the byte bound" })
    else
      pcall(dispatchLine, line)
    end
  end
  pending = string.sub(buffered, start)
end

local hooks = { dialog = false, radial = false, housing = false }pcall(function()
  hooks.dialog = installDialog()
  hooks.radial = installMenu("radialMenu", radial)
  hooks.housing = installMenu("HousingRadialMenu", housing)
  loadAnswered()
end)

local update = rawget(_G, "OnUpdate")
local wrapped = false
if type(update) == "function" then
  rawset(_G, "OnUpdate", function(...)
    update(...)
    frames = frames + 1
    if frames % POLL_FRAMES == 0 then
      pcall(poll)
    end
  end)
  wrapped = true
end

writeResult({
  event = "ready",
  version = 1,
  commands = COMMAND_FILE,
  results = RESULT_FILE,
  poll_frames = POLL_FRAMES,
  on_update = wrapped,
  dialog = hooks.dialog,
  radial = hooks.radial,
  housing = hooks.housing,
})
