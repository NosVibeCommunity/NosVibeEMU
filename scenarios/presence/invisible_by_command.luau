-- A `$` line in game runs the same command as world.invisible, through the in-game front end
-- (docs/spec/toolkit/commands.md §6), in both modes: the answer comes back in the caller's own chat, green; a player
-- below the command's role gets nothing at all; an unknown command gets a red line.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:expect("in")

keeper:send("$invisible on")
assert_eq(ada:expect("out").id, keeper.id, "Ada no longer sees the game master")
local answer = keeper:expect("say")
assert_eq({ answer.kind, answer.id, answer.color }, { 1, keeper.id, 12 }, "the answer, green, from its own character")

-- A player may not: nothing, not even an error (a player does not learn which commands exist).
ada:send("$invisible")
ada:expect_none("say")

-- An unknown command: a red line.
keeper:send("$nosuch")
assert_eq(keeper:expect("say").color, 11, "an unknown command answers red")

keeper:send("$invisible off")
assert_eq(ada:expect("in").name, "Keeper", "visible again")
assert_eq(keeper:expect("say").color, 12)
