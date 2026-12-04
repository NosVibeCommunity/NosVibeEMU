-- A walk beyond the tolerance is refused (docs/spec/world/movement.md §2.4, §2.6): at speed 14 an adventurer reaches
-- 5 + 14 × 0.4 = 10.6 cells, so 11 cells east is too far. The walker gets its `cond`, then everyone on the map,
-- the walker too, gets `tp` back on the cell it stands on; nobody sees a `mv`.
local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
local bo = quick_login("bo", { map = 3, x = 30, y = 3 })
ada:expect("in")
bo:expect("in")

ada:send("walk 12 2 0 14")
assert_eq(ada:expect("cond").speed, 14, "cond first")
local back = ada:expect("tp")
assert_eq({ back.id, back.x, back.y }, { ada.id, 1, 2 }, "the walker is put back")
local seen = bo:expect("tp")
assert_eq({ seen.id, seen.x, seen.y }, { ada.id, 1, 2 }, "Bo is told Ada stays")
bo:expect_none("mv")

local stays = world.player("Ada")
assert_eq({ stays.x, stays.y }, { 1, 2 }, "Ada did not move")
