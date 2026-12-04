-- `player.teleport` with a map and a cell (docs/spec/toolkit/commands.md §7): a map change to that cell; the old map
-- sees the player go.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
bo:expect("in")

local moved = world.teleport("Ada", 3, 10, 2)
assert_eq({ moved.map, moved.x, moved.y, moved.changed_map }, { 3, 10, 2, true })
assert_eq(ada:expect("c_map").entering, false, "leaving the town")
ada:expect("mapout")
local at = ada:expect("at")
assert_eq({ at.map, at.x, at.y }, { 3, 10, 2 }, "in the corridor")
assert_eq(bo:expect("out").id, ada.id, "Bo sees Ada go")
