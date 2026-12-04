-- A game master teleports in game with `$tp` (docs/spec/toolkit/commands.md §6-7): the words are placed by position,
-- a player left out is the caller. A player may not: it gets nothing, and nobody moves.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:expect("in")
keeper:received()

keeper:send("$tp 9 6")
local own = keeper:expect("tp")
assert_eq({ own.id, own.x, own.y }, { keeper.id, 9, 6 }, "the game master moves itself")
assert_eq(keeper:expect("say").color, 12, "answered green")

assert_eq(ada:expect("tp").id, keeper.id, "Ada sees the game master move")
keeper:send("$tp 13 7 Ada")
local other = ada:expect("tp")
assert_eq({ other.id, other.x, other.y }, { ada.id, 13, 7 }, "and moves Ada")
keeper:expect("say")

ada:send("$tp 5 6")
ada:expect_none("say")
ada:expect_none("tp")
assert_eq(world.player("Ada").x, 13, "Ada did not move herself")
