-- `$kick` (`session.kick`, docs/spec/toolkit/commands.md §7, decision D176; the reference server's `kick`): a game
-- master ends a player's connection; it leaves the world with its final save. A player may not.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:received()

ada:send("$kick Keeper")
ada:expect_none("say")

keeper:send("$kick ada")
local kicked = keeper:expect("say")
assert_eq({ kicked.color, kicked.message }, { 12, "Kicked Ada (channel 1)." })
assert_eq(#world.players(), 1, "Ada left the world")
