-- A map drawn as another client map (docs/spec/content/reload.md §5, "client map changed", D36): its players change
-- map to the same map, so their clients load the new client map from `at`.
setup({ channels = 2 })

-- The synthetic maps (synthetic-content/maps/maps.toml), and the file of a list of them.
local function synthetic_maps()
    return {
        { id = 1, name_id = 1001, music = 1, linked = 5 },
        { id = 2, name_id = 1002, music = 2 },
        { id = 3, name_id = 1003, music = 3 },
        { id = 4, name_id = 1004, music = 4 },
        { id = 5, client_map = 1, name_id = 1005, music = 5, linked = 1 },
        { id = 7, name_id = 1007, music = 7 },
    }
end

local function maps_file(list)
    local lines = {}
    for _, map in list do
        table.insert(lines, "[[map]]")
        for _, key in { "id", "client_map", "name_id", "music" } do
            if map[key] ~= nil then
                table.insert(lines, key .. " = " .. map[key])
            end
        end
        table.insert(lines, 'flags = ["base"]')
        if map.linked ~= nil then
            table.insert(lines, "linked = " .. map.linked)
        end
        table.insert(lines, "")
    end
    return table.concat(lines, "\n")
end

local ada = quick_login("ada")
local bo = quick_login("bo", { map = 5, x = 12, y = 6 })
ada:expect("in")
local before = content.status()

-- The town's twin (map 5) is drawn as client map 6 instead of the town's 1: Bo, on it, changes map to the same map,
-- on the same cell (still walkable on the new grid), and his client loads client map 6 (`at`); the town, linked to
-- the twin, sees him go and come back.
local maps = synthetic_maps()
maps[5].client_map = 6
local report = content.edit({ ["maps/maps.toml"] = maps_file(maps) })
assert_eq(report.result, "applied", "the twin is redrawn")
assert_eq(report.diff.parts.map_grid.changed, { 5 }, "its grid changes")
local redrawn = {}
for _, shard in report.impact do
    for _, character in shard.on_redrawn_maps do
        table.insert(redrawn, character)
    end
end
assert_eq(redrawn, { bo.id }, "the dry run names Bo")

bo:expect("mapout")
local join = bo:expect_join()
local at = find(join, "at")
assert_eq({ at.map, at.x, at.y }, { 6, 12, 6 }, "client map 6, the same cell")
assert_eq(find(join, "c_map").name_id, 1005, "the twin still")
assert_eq(ada:expect("out").id, bo.id, "the town sees Bo go")
assert_eq(ada:expect("in").name, "Bo", "and come back")
local seen = world.player("Bo")
assert_eq({ seen.map, seen.x, seen.y }, { 5, 12, 6 }, "on the twin")
assert_eq(content.check().violations, {}, "on a walkable cell")

local back = content.reset()
assert_eq(back.digest, before.digest, "the town's grid again")
bo:expect("mapout")
assert_eq(find(bo:expect_join(), "at").map, 1, "client map 1 again")
