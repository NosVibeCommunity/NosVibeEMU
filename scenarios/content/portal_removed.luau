-- A portal removed from a live map (docs/spec/content/reload.md §5): `mapclear` to the map's players, then the
-- portals that are left; a request where it stood finds none.
setup({ channels = 2 })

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

local ada = quick_login("ada", { map = 1, x = 2, y = 7 })
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:expect("in")

-- Portal 2 (the town's door to the corridor) is removed: the town's clients clear what they drew and are sent the
-- portals that are left; the corridor's way back stays.
local list = synthetic_portals()
table.remove(list, 2)
local report = content.edit({ ["portals/portals.toml"] = portals_file(list) })
assert_eq(report.result, "applied", "the portal is removed")
assert_eq({ report.diff.parts.portals.removed, report.diff.parts.portals.maps }, { { 2 }, { 1 } }, "one, on the town")
for _, client in { ada, bo } do
    client:expect_next("mapclear")
    local gp = client:expect_next("gp")
    assert_eq({ gp.portal, gp.x, gp.y }, { 1, 22, 6 }, client.name .. " draws the portal that is left")
    client:expect_none("gp")
end
cy:expect_none("mapclear")

-- Next to where the portal stood, a portal request finds none.
time.advance(2000)
ada:send("preq")
ada:expect_none("mapout")
assert_eq(world.player("Ada").map, 1, "Ada stays in the town")
assert_eq(content.check().violations, {}, "nothing to repair")
