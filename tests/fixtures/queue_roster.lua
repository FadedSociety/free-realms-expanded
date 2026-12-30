-- A reply may arrive between the first queue selection and Invite Friends.
local pirate = {[0]=41, [15]=0, [16]=15}
local other = {[0]="13", [15]=4, [16]=9}
local rows = {other, pirate}
local ds = {
  GetRowCount=function() return #rows end,
  GetData=function(_, i, col) return rows[i+1][col] end,
}
DsTable = {Find=function(key) assert(key == "queues"); return ds end}
Ui = {GetString=function(key) return key == "InQueue" and "@1 Waiting" or key end}
Logger = {print=function() end}
local writes, back, invites, lists = 0, 0, 0, 0
local values = {[2]="1", [3]="-"}
local function invoke(_, name, slot, label, value)
  writes = writes + 1
  if name == "showBackButton" then back = back + 1 end
  if name == "setGameOption" then
    assert((slot == 2 and label == "Waiting") or (slot == 3 and label == "AvgWait"))
    values[slot] = value
  end
end
local l = Lobby
l.isShown, l.matchmaking, l.isLeader = true, true, true
l.paneTop, l.paneBottom = {Invoke=invoke}, {Invoke=invoke}
l.queuesDS, l.selectedGame, l.currentQueueID = "queues", "41", 41
l.ShowLeftPane = function() end
l.GroupDataUpdated = function() invites = invites + 1 end
l.lastOffset, l.lastCount = 7, 12
l.QueuesPopulate = function(_, offset, count)
  assert(offset == 7 and count == 12)
  lists = lists + 1
end
local function check(waiting, average)
  assert(values[2] == waiting and values[3] == average, values[2] .. "/" .. values[3])
end
l:JoinQueueMulti()
check("0", "15")
assert(l.myMode == 6 and back == 1 and invites == 1)
local drawn = writes
pirate[15], pirate[16] = 1, 0
l:QueuesUpdated()
check("1", "-")
assert(writes == drawn + 2 and back == 1 and invites == 1 and lists == 0)
-- Back reselects the same queue; the next admission changes only occupancy.
l.myMode = 7
l:QueuesUpdated()
assert(lists == 1)
values[3], pirate[15], pirate[16] = "15", 0, 15
l:JoinQueueMulti()
check("0", "15")
assert(back == 2 and invites == 2)
-- Never use an old index or carry a previous row into the new selection.
drawn = writes
l.selectedGame = "13"
l:QueuesUpdated()
assert(writes == drawn)
l.currentQueueID = "13"
rows = {pirate, other}
l:QueuesUpdated()
check("4", "9")
drawn = writes
rows = {pirate}
l:QueuesUpdated()
rows = {other}
other[15] = 1
l.isShown = false
l:QueuesUpdated()
l.isShown, l.matchmaking = true, false
l:QueuesUpdated()
l.matchmaking, l.paneBottom = true, nil
l:QueuesUpdated()
assert(writes == drawn and lists == 1 and back == 2 and invites == 2)
check("4", "9")
