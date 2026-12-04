-- A game master moves itself to another channel in game, `$channel.move 2` (docs/spec/world/channels.md §3: the
-- player left out is the caller), reading the command's answer before the move; a player may not, and gets nothing.
setup({ channels = 2 })
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:expect("in")
keeper:received()

ada:send("$channel.move 2")
ada:expect_none("say")
ada:expect_none("mz")

keeper:send("$channel.move 2")
-- The answer in the chat first, then the move (docs/spec/world/channels.md §1 step 6).
local answer = keeper:expect("say")
assert_eq({ answer.color, answer.message }, { 12, '{"player":"Keeper","character":' .. keeper.id .. ',"channel":2}' })
keeper:expect("mz")
assert_eq(ada:expect("out").id, keeper.id, "Ada sees the game master go")
local moved = keeper:follow()
assert_eq(moved.channel, 2)
