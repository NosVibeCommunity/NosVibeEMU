-- A portal without an arrival cell leads to a random open cell of its map (docs/spec/world/portals.md §2.2): the
-- field's portal 4 (30, 18) to the safe room, map 4. Which cell depends on the world's seed (the simulator's is the
-- script's; a live server keeps its own: scenarios.md open question 3), so only the map is checked, and that the
-- player stands where `at` said.
local cy = quick_login("cy", { map = 2, x = 29, y = 17 })
cy:received()
time.advance(2000)

cy:send("preq")
local at = cy:expect("at")
assert_eq(at.map, 4, "in the safe room")
local seen = world.player("Cy")
assert_eq({ seen.map, seen.x, seen.y }, { 4, at.x, at.y }, "where at said")
