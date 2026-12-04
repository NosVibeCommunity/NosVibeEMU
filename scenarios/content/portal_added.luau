-- A portal added to a live map (docs/spec/content/reload.md §5, "Portals"): the players of the map are sent its `gp`,
-- nothing else; the players of other maps hear nothing; a player who joins later draws it with the others.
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

local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:expect("in")

local list = synthetic_portals()
table.insert(list, { id = 8, map = 1, x = 20, y = 12, to_map = 2, to_x = 5, to_y = 5 })
local report = content.edit({ ["portals/portals.toml"] = portals_file(list) })
assert_eq(report.result, "applied", "the portal is added")
assert_eq(
    { report.diff.parts.portals.added, report.diff.parts.portals.maps },
    { { 8 }, { 1 } },
    "one portal added, on the town"
)
assert_eq(report.readers[1].reconcilers, { "portals" }, "the portals system reconciles its clients")

-- The town's players are sent the new portal alone; the field hears nothing.
for _, client in { ada, bo } do
    local gp = client:expect_next("gp")
    assert_eq({ gp.x, gp.y, gp.destination, gp.portal, gp.disabled }, { 20, 12, 2, 8, false }, client.name)
    client:expect_none("gp")
    client:expect_none("mapclear")
end
cy:expect_none("gp")

-- A player who joins the town now is sent it with the others.
local dee = quick_login("dee")
local drawn = {}
for _, packet in dee.join do
    if packet.header == "gp" then
        table.insert(drawn, { packet.x, packet.y, packet.destination, packet.portal, packet.disabled })
    end
end
assert_eq(drawn, gps_of(list, 1), "the join draws the new portal")
assert_eq(content.check().violations, {}, "nothing to repair")
