-- The client's answer to a portal dialog, `#preq^1`, takes the portal like `preq` (docs/spec/world/portals.md §2).
local ada = quick_login("ada", { x = 21, y = 6, map = 1 })
ada:received()
time.advance(2000)

ada:send("#preq^1")
assert_eq(ada:expect("at").map, 2, "in the field")
