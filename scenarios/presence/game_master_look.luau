-- A game master is drawn as one (docs/spec/world/entry.md §2): authority 3 in its `c_info`, the game master flag in
-- its `at`, mode 2 in its `eq`. Invisible, its next map join says so: `c_info` invisible, `eq` mode 6.
local keeper = quick_login("keeper")
assert_eq(find(keeper.join, "c_info").authority, 3, "authority")
assert_eq(find(keeper.join, "at").gm_flag, 2, "the flag of a game master")
assert_eq(find(keeper.join, "eq").gm_mode, 2, "drawn as a game master")

world.invisible("Keeper", true)
world.teleport("Keeper", 2, 5, 5)
local join = keeper:expect_join()
local info = find(join, "c_info")
assert_eq({ info.authority, info.invisible }, { 3, true }, "invisible in its own c_info")
assert_eq(find(join, "eq").gm_mode, 6, "drawn as an invisible game master")
