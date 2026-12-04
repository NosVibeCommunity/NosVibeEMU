-- An accepted walk marks the player for its next save; a refused one changes nothing (docs/spec/world/movement.md
-- §2.5-2.6). Leaving saves where Ada stands: entering again puts her on the accepted walk's target.
local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
ada:expect("at")

ada:send("walk 9 3 0 14")
ada:expect("cond")
assert_eq(world.player("Ada").save.dirty, true, "the walk waits for a save")
ada:send("walk 30 3 0 14")
assert_eq(ada:expect("tp").x, 9, "refused: Ada stays on (9, 3)")
ada:leave()

local again = login("ada")
local at = again:expect("at")
assert_eq({ at.map, at.x, at.y }, { 3, 9, 3 }, "back where the accepted walk took her")
