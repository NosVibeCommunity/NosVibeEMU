-- A reload that blocks cells under players (docs/spec/content/reload.md §5, "cells changed"): the engine's grid
-- reconciler puts each player whose cell is no longer walkable on the nearest walkable cell, forgets its walk in
-- flight, and tells the map (`tp`); a player whose cell stays walkable is left alone. Bo stands on (14, 6), Ada walks
-- to (16, 6); both cells are blocked on the town's grid (client map 1, which the town's twin, map 5, is drawn on too).
setup({ channels = 2 })

-- The town's grid (synthetic-content/drawings/1.txt) with `cells` blocked.
local function town(cells)
    local rows = {
        "########################",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "########################",
    }
    for _, cell in cells do
        local x, y = cell[1], cell[2]
        local row = rows[y + 1]
        rows[y + 1] = string.sub(row, 1, x) .. "#" .. string.sub(row, x + 2)
    end
    return table.concat(rows, "\n") .. "\n"
end

local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy", { map = 1, x = 20, y = 10 })
ada:send("walk 16 6 0 14")
ada:expect("cond")
bo:expect("mv")
cy:expect("mv")

local before = content.status()
local report = content.edit({ ["grids/1.txt"] = town({ { 14, 6 }, { 16, 6 } }) })
assert_eq(report.result, "applied", "the blocked cells are applied")
assert_eq(report.version, before.version + 1, "a new version")
assert_eq(report.diff.parts.map_grid.changed, { 1, 5 }, "the town and its twin, drawn on its grid")
local blocked = {}
for _, shard in report.impact do
    for _, character in shard.on_blocked_cells do
        table.insert(blocked, character)
    end
end
table.sort(blocked)
assert_eq(blocked, { ada.id, bo.id }, "the dry run names the players on blocked cells")
for _, shard in report.shards do
    assert_eq(shard.state, "settled", "every shard settled")
    for _, item in shard.items do
        assert_eq(item.ran, item.queued, "every reconcile item ran")
    end
end

-- Every player of the map is told of each move (`tp`); Cy keeps its cell.
local moved = {}
for _, client in { ada, bo } do
    local seen = world.player(client.name)
    assert_eq(seen.map, 1, client.name .. " is on the town still")
    moved[client.id] = { seen.x, seen.y }
end
assert_eq(moved[ada.id], { 16, 5 }, "Ada, on the nearest walkable cell")
assert_eq(moved[bo.id], { 14, 5 }, "Bo, on the nearest walkable cell")
for _, client in { ada, bo, cy } do
    for _ = 1, 2 do
        local tp = client:expect("tp")
        assert_eq({ tp.x, tp.y }, moved[tp.id], client.name .. " sees each move")
    end
    client:expect_none("tp")
end
assert_eq(world.player("Cy").x, 20, "Cy keeps its cell")
assert_eq(content.check().violations, {}, "the checkers agree with the new grid")

-- Back to the folder's grid: the same digest as before, nobody moved.
local back = content.reset()
assert_eq({ back.result, back.digest }, { "applied", before.digest }, "the first grid again")
bo:expect_none("tp")
