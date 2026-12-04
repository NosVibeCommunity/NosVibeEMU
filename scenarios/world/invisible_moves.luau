-- An invisible game master's moves are shown to nobody (docs/spec/world/movement.md §1, §2.6, §3, §4): its walk is
-- answered to itself only, a refused walk's `tp` goes to itself only, it sits for itself only, and it does not turn.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:expect("in")
world.invisible("Keeper", true)
ada:expect("out")
keeper:received()

keeper:send("walk 8 6 0 14")
assert_eq(keeper:expect("cond").id, keeper.id, "its own answer")
keeper:send("walk 8 13 0 14")
keeper:expect("cond")
assert_eq(keeper:expect("tp").y, 6, "its refusal, to itself")
keeper:send("rest 1 1 " .. keeper.id)
assert_eq(keeper:expect("rest").sitting, true, "it sits, for itself")
keeper:send("dir 3 1 " .. keeper.id)
keeper:expect_none("dir")

assert_eq(#ada:received(), 0, "Ada saw nothing of it")
