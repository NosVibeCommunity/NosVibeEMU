-- Leaving saves where the character stands; entering again puts it there (docs/spec/world/saves.md).
local ada = quick_login("ada")
ada:expect("at")

-- A teleport on its map moves it at once (tp) and marks its position for the next save.
local moved = world.teleport("Ada", nil, 5, 2)
assert_eq({ moved.map, moved.x, moved.y, moved.changed_map }, { 1, 5, 2, false })
local tp = ada:expect("tp")
assert_eq({ tp.id, tp.x, tp.y }, { ada.id, 5, 2 }, "tp")
assert_eq(world.player("Ada").save.dirty, true, "the position waits for a save")
ada:leave()

-- `login` plays the stored character as it was saved, without applying the fixture again.
local again = login("ada")
assert_eq(again.id, ada.id, "the same character")
local at = again:expect("at")
assert_eq({ at.map, at.x, at.y }, { 1, 5, 2 }, "where it left")
