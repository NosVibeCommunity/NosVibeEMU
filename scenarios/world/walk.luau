-- An accepted walk (docs/spec/world/movement.md §2.5): the walker stands on the target at once and gets its `cond`;
-- the rest of the map sees it walk there (`mv`), at the walker's speed. The corridor (map 3) is free of obstacles
-- for ten cells east of Ada.
local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
local bo = quick_login("bo", { map = 3, x = 30, y = 3 })
ada:expect("in")
bo:expect("in")

ada:send("walk 11 2 0 14")
local cond = ada:expect("cond")
assert_eq({ cond.id, cond.speed, cond.cannot_move }, { ada.id, 14, false }, "the walker's cond, at its speed")
ada:expect_none("mv")
local mv = bo:expect("mv")
assert_eq({ mv.kind, mv.id, mv.x, mv.y, mv.speed }, { 1, ada.id, 11, 2, 14 }, "Bo sees Ada walk")

local seen = world.player("Ada")
assert_eq({ seen.map, seen.x, seen.y }, { 3, 11, 2 }, "Ada stands on the target")
