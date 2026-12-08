-- `$kick` (`session.kick`, docs/spec/toolkit/commands.md §7, decision D176; the reference server's `kick`): a game
-- master ends a player's connection; it leaves the world with its final save. A player may not; nobody kicks a player
-- of its own role or higher, on its channel or another (council R1-2); `$kick` alone names nobody (council R1-7).
setup({ channels = 2 })
local ada = quick_login("ada")
local keeper = quick_login("keeper")
local brawler = quick_login("brawler")
local root = quick_login("root", { channel = 2 })
ada:received()

ada:send("$kick Keeper")
ada:expect_none("say")

keeper:send("$kick")
local alone = keeper:expect("say")
assert_eq(alone.color, 11, "a usage error, red")
assert(string.find(alone.message, "player", 1, true), alone.message)
keeper:expect("say")
assert_eq(#world.players(), 4, "nobody kicked, the game master included")

keeper:send("$kick Brawler")
local equal = keeper:expect("say")
assert_eq({ equal.color, equal.message }, { 11, "kick: you may not kick a player of your role or higher" })
keeper:send("$kick Root")
local higher = keeper:expect("say")
assert_eq({ higher.color, higher.message }, { 11, "kick: you may not kick a player of your role or higher" })
assert_eq(#world.players(), 4, "the game master and the administrator on channel 2 stay")

keeper:send("$kick ada")
local kicked = keeper:expect("say")
assert_eq({ kicked.color, kicked.message }, { 12, "Kicked Ada (channel 1)." })
assert_eq(#world.players(), 3, "Ada left the world")

-- The administrator kicks the game master from the other channel; the operator may kick anyone.
root:send("$kick Keeper")
local by_admin = root:expect("say")
assert_eq({ by_admin.color, by_admin.message }, { 12, "Kicked Keeper (channel 1)." })
world.command("session.kick", { player = "Root" })
world.command("session.kick", { player = "Brawler" })
assert_eq(#world.players(), 0, "everyone kicked")
