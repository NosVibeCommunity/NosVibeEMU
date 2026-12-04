-- `player.teleport` with a map alone (docs/spec/toolkit/commands.md §7): a map change to a random open cell of it.
-- The cell depends on the seed (scenarios.md open question 3): the answer, `at` and the world agree on it.
local ada = quick_login("ada")
ada:received()

local moved = world.teleport("Ada", 2)
assert_eq({ moved.map, moved.changed_map }, { 2, true })
local at = ada:expect("at")
assert_eq({ at.map, at.x, at.y }, { 2, moved.x, moved.y }, "at names the answer's cell")
