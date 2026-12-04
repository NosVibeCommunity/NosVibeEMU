-- `player.teleport` with a cell and no map (docs/spec/toolkit/commands.md §7): on its own map at once, the whole map,
-- the player too, told with `tp`; no map change.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")
bo:expect("in")

local moved = world.teleport("Ada", nil, 20, 11)
assert_eq({ moved.map, moved.x, moved.y, moved.changed_map }, { 1, 20, 11, false })
for _, client in { ada, bo } do
    local tp = client:expect("tp")
    assert_eq({ tp.id, tp.x, tp.y }, { ada.id, 20, 11 }, client.name)
end
ada:expect_none("c_map")
bo:expect_none("out")
