-- `player.teleport` with the player's own map and a cell is a map change all the same (docs/spec/toolkit/commands.md
-- §7, as the reference server's `tp` with a map): it leaves the town and joins it again; Bo sees it go and come.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
bo:expect("in")

local moved = world.teleport("Ada", 1, 20, 11)
assert_eq({ moved.map, moved.x, moved.y, moved.changed_map }, { 1, 20, 11, true })
ada:expect("mapout")
local at = ada:expect("at")
assert_eq({ at.map, at.x, at.y }, { 1, 20, 11 })
assert_eq(bo:expect("out").id, ada.id, "Bo sees Ada go")
local back = bo:expect("in")
assert_eq({ back.name, back.x, back.y }, { "Ada", 20, 11 }, "and come again")
