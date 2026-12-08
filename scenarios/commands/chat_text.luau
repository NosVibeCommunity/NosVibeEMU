-- A `$` answer reads as text in the chat (decision D171, docs/spec/toolkit/commands.md §6): green sentences and lists
-- of one line per entry, never JSON; MCP answers the same command's JSON unchanged.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:received()

keeper:send("$online")
assert_eq(keeper:expect("say").message, "2 online:", "a list's head")
assert_eq(keeper:expect("say").message, "Ada lv 1 adventurer, ch 1, map 1 (12, 6)")
assert_eq(keeper:expect("say").message, "Keeper lv 1 adventurer, ch 1, map 1 (10, 6)")

keeper:send("$tp 11 6")
keeper:expect("tp")
local moved = keeper:expect("say")
assert_eq({ moved.color, moved.message }, { 12, "Teleported Keeper to map 1 (11, 6)." }, "a sentence")

keeper:send("$maps 1")
assert_eq(string.match(keeper:expect("say").message, "^map 1 ch 1 #.+: 2 players, active$") ~= nil, true, "a map")

keeper:send("$pos Ada")
assert_eq(keeper:expect("say").message, "Ada: map 1 (12, 6), facing 2, channel 1.")

-- MCP: the JSON, as before.
local answer = world.command("player.position", { player = "Ada" })
assert_eq({ answer.player, answer.map, answer.x, answer.y, answer.channel }, { "Ada", 1, 12, 6, 1 }, "the JSON")
