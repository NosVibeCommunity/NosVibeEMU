-- A portal moved to another cell (docs/spec/content/reload.md §5): the players of its map clear what they drew
-- (`mapclear`) and are sent every portal of the map again, as the reference server does when a portal goes; a player
-- standing where it stood stays, and a portal request reads the new cells.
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

local ada = quick_login("ada", { map = 1, x = 21, y = 6 })
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:expect("in")

-- Portal 1 moves one cell south: the town's clients clear what they drew (`mapclear`) and are sent every portal of
-- the map again, each its own map's.
local list = synthetic_portals()
list[1].y = 7
local report = content.edit({ ["portals/portals.toml"] = portals_file(list) })
assert_eq(report.result, "applied", "the portal moves")
assert_eq(report.diff.parts.portals.changed, { 1 }, "one portal changed")
for _, client in { ada, bo } do
    client:expect_next("mapclear")
    local drawn = {}
    for _ = 1, 2 do
        local gp = client:expect_next("gp")
        table.insert(drawn, { gp.x, gp.y, gp.destination, gp.portal, gp.disabled })
    end
    assert_eq(drawn, gps_of(list, 1), client.name .. " draws the town's portals again")
end
cy:expect_none("mapclear")

-- Ada stands where the portal was: she stays; a portal request is read on the new cells.
assert_eq({ world.player("Ada").x, world.player("Ada").y }, { 21, 6 }, "Ada keeps her cell")
time.advance(2000)
world.teleport("Ada", nil, 21, 8)
ada:expect("tp")
ada:send("preq")
ada:expect("mapout")
assert_eq(find(ada:expect_join(), "at").map, 2, "the moved portal leads to the field")
assert_eq(content.check().violations, {}, "nothing to repair")
