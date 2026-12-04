-- `channel.move` refuses the player's own channel (docs/spec/world/channels.md §3). A channel no shard owns is the
-- host's to refuse (§2): the command answers, the move is cancelled after the save, and the player stays.
setup({ channels = 2 })
local ada = quick_login("ada")
ada:received()

local ok, why = pcall(world.command, "channel.move", { channel = 1, player = "Ada" })
assert_eq(ok, false, "the own channel is refused")
assert(string.find(tostring(why), "on that channel already", 1, true), tostring(why))

world.command("channel.move", { channel = 9, player = "Ada" })
ada:expect_none("mz")
ada:send("walk 13 6 0 14")
ada:expect("cond")
assert_eq(world.player("Ada").x, 13, "still in the world on channel 1")
