-- `$pos` (`player.position`, docs/spec/toolkit/commands.md §7; the reference server's `position`): where a player
-- stands, the direction it faces and its channel; the caller when left out.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:received()

keeper:send("$pos")
assert_eq(keeper:expect("say").message, "Keeper: map 1 (10, 6), facing 2, channel 1.", "the caller")
ada:send("dir 1 1 " .. ada.id)
keeper:send("$position ada")
assert_eq(keeper:expect("say").message, "Ada: map 1 (12, 6), facing 1, channel 1.", "another player, by name")
local answer = world.command("player.position", { player = "Ada" })
assert_eq({ answer.direction, answer.channel }, { 1, 1 }, "the JSON over MCP")
