-- A portal is taken from its cell or one of the eight around it (docs/spec/world/portals.md §2.1 step 4). Two cells
-- away from portal 1 (22, 6), nothing happens and nothing is said; one step closer, it is taken.
local ada = quick_login("ada", { x = 20, y = 6, map = 1 })
ada:received()
time.advance(2000)

ada:send("preq")
ada:expect_none("say")
ada:expect_none("c_map")
assert_eq(world.player("Ada").map, 1, "still in the town")

ada:send("walk 21 6 0 14")
ada:expect("cond")
ada:send("preq")
assert_eq(ada:expect("at").map, 2, "taken from the next cell")
