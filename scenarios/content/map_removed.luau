-- A map removed with a player on it (docs/spec/content/reload.md §5, "map removed"): the player goes to the safe
-- place by a map change and is saved there; the portals into the map go; the dry run warns of the characters saved on
-- it. Then the map comes back.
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

-- The synthetic portals (synthetic-content/portals/portals.toml), and the file of a list of them.
local function synthetic_portals()
    return {
        { id = 1, map = 1, x = 22, y = 6, to_map = 2, to_x = 3, to_y = 10 },
        { id = 2, map = 1, x = 1, y = 6, to_map = 3, to_x = 3, to_y = 2 },
        { id = 3, map = 2, x = 1, y = 10, to_map = 1, to_x = 20, to_y = 6 },
        { id = 4, map = 2, x = 30, y = 18, to_map = 4 },
        { id = 5, map = 3, x = 1, y = 2, to_map = 1, to_x = 3, to_y = 6 },
        { id = 7, map = 3, x = 38, y = 2, to_map = 3, to_x = 5, to_y = 2 },
        { id = 6, map = 4, x = 6, y = 6, to_map = 1, to_x = 12, to_y = 6 },
    }
end

local function portals_file(list)
    local lines = {}
    for _, portal in list do
        table.insert(lines, "[[portal]]")
        for _, key in { "id", "map", "x", "y", "to_map", "to_x", "to_y" } do
            if portal[key] ~= nil then
                table.insert(lines, key .. " = " .. portal[key])
            end
        end
        table.insert(lines, "type = -1")
        if portal.disabled then
            table.insert(lines, "disabled = true")
        end
        table.insert(lines, "")
    end
    return table.concat(lines, "\n")
end

-- The `gp` lines a client is sent for the portals of `map` in `list`, in portal order: { x, y, destination, portal,
-- disabled }.
local function gps_of(list, map)
    local gps = {}
    for _, portal in list do
        if portal.map == map then
            table.insert(gps, { portal.x, portal.y, portal.to_map, portal.id, portal.disabled == true })
        end
    end
    table.sort(gps, function(a, b)
        return a[4] < b[4]
    end)
    return gps
end

local ada = quick_login("ada")
local cy = quick_login("cy", { map = 3, x = 10, y = 2 })
local before = content.status()

-- The corridor (map 3) goes, with the portals on it and into it: Cy, on it, goes to the safe room (the world's safe
-- place, map 4 at (3, 3)); the town's door to it goes (`mapclear`, then the portal left).
local maps = synthetic_maps()
table.remove(maps, 3)
local portals = synthetic_portals()
local kept = {}
for _, portal in portals do
    if portal.map ~= 3 and portal.to_map ~= 3 then
        table.insert(kept, portal)
    end
end
local report = content.edit({ ["maps/maps.toml"] = maps_file(maps), ["portals/portals.toml"] = portals_file(kept) })
assert_eq(report.result, "applied", "the corridor is removed")
assert_eq(report.diff.parts.map_grid.removed, { 3 }, "the map goes")
assert_eq(report.diff.parts.portals.removed, { 2, 5, 7 }, "with its portals")
local removed = {}
for _, shard in report.impact do
    for _, character in shard.on_removed_maps do
        table.insert(removed, character)
    end
end
assert_eq(removed, { cy.id }, "the dry run names Cy")
local saved = {}
for _, entry in report.saved do
    saved[entry.map] = entry.characters
end
assert_eq(saved[3] ~= nil and saved[3] >= 1, true, "Cy is saved on the corridor: a warning")

cy:expect("mapout")
local at = find(cy:expect_join(), "at")
assert_eq({ at.map, at.x, at.y }, { 4, 3, 3 }, "Cy is in the safe room")
ada:expect_next("mapclear")
assert_eq(ada:expect_next("gp").portal, 1, "the town's portal that is left")
assert_eq(content.check().violations, {}, "nobody on a removed map")

cy:leave()
local again = login("cy")
assert_eq(find(again.join, "at").map, 4, "saved in the safe room")

local back = content.reset()
assert_eq({ back.result, back.digest }, { "applied", before.digest }, "the corridor again")
assert_eq(back.diff.parts.map_grid.added, { 3 }, "added back")
