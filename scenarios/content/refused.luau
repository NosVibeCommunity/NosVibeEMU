-- A refused change set (docs/spec/content/reload.md §6): every problem is answered with its file, line, field and
-- reason, and nothing changes: not the version, not the digest, not the world.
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
local before = content.status()

-- A portal to a map that does not exist: the change set is refused whole, with the file, line, field and reason of
-- every problem; nothing changed, nothing was sent.
local list = synthetic_portals()
table.insert(list, { id = 8, map = 1, x = 20, y = 12, to_map = 99, to_x = 1, to_y = 1 })
local report = content.edit({ ["portals/portals.toml"] = portals_file(list), ["maps/none.toml"] = "[[map]]\nid = 6\n" })
assert_eq({ report.result, report.version }, { "refused", before.version }, "refused: the same version")
assert_eq(report.reason, "the content is refused", "the content's problems")
local files = {}
for _, problem in report.problems do
    files[problem.file] = true
    assert_eq(type(problem.reason), "string", "each with its reason")
end
assert_eq(files, { ["portals/portals.toml"] = true, ["maps/none.toml"] = true }, "every problem of both files")
ada:expect_none("gp")
ada:expect_none("mapclear")
local after = content.status()
assert_eq({ after.version, after.digest }, { before.version, before.digest }, "the world runs what it ran")
assert_eq(#after.overlay, 2, "the files stay laid over until reset")

-- Cleared, the overlay changes nothing: the folder's content is the one running.
assert_eq(content.reset().result, "unchanged", "nothing to apply")
assert_eq(content.status().overlay, {}, "the overlay is empty")
