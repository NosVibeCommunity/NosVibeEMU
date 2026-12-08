-- A rollback (`content.rollback`, docs/spec/content/reload.md §6, D43): a new version with the old one's digest,
-- through the same pipeline; a version that was never kept is refused.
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
local first = content.status()

-- Two changes, then back to the first version: a new version with its digest, through the same pipeline (the
-- clients are sent what changed back).
local maps = synthetic_maps()
maps[1].music = 9
local music = content.edit({ ["maps/maps.toml"] = maps_file(maps) })
assert_eq(music.result, "applied", "the town's music")
ada:expect_none("gp")
local list = synthetic_portals()
list[1].disabled = true
local disabled = content.edit({ ["portals/portals.toml"] = portals_file(list) })
assert_eq(disabled.version, music.version + 1, "a second version")
assert_eq(ada:expect_next("gp").disabled, true, "the portal is drawn disabled")

local back = content.rollback(first.version)
assert_eq(back.result, "applied", "rolled back")
assert_eq(
    { back.version, back.digest, back.origin, back.rollback_to },
    { disabled.version + 1, first.digest, "rollback", first.version },
    "a new version with the first one's digest"
)
assert_eq(ada:expect_next("gp").disabled, false, "the portal is drawn enabled again")
local status = content.status()
assert_eq(status.versions[1].version, back.version, "the newest first")
assert_eq(content.check().violations, {}, "the world agrees")

-- Back to the version of the music only, then to one not kept.
local middle = content.rollback(music.version)
assert_eq(middle.digest, music.digest, "the music's version")
ada:expect_none("gp")
local unknown = content.rollback(first.version + 1000)
assert_eq({ unknown.result, unknown.version }, { "refused", middle.version }, "a version never made is refused")
