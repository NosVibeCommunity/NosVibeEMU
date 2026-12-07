-- Retention (`[content] retain`, 8 by default; D43): a version is kept while it is among the last eight or pinned.
-- Past them it is released, in the simulator as on a server: content.status no longer lists it and a rollback to it
-- is refused (council P3B r2, W6: the runner keeps no reference to a run's start version).

-- The synthetic maps (synthetic-content/maps/maps.toml) with the town's music `music`, as a file.
local function maps_file(music)
    local maps = {
        { id = 1, name_id = 1001, music = music, linked = 5 },
        { id = 2, name_id = 1002, music = 2 },
        { id = 3, name_id = 1003, music = 3 },
        { id = 4, name_id = 1004, music = 4 },
        { id = 5, client_map = 1, name_id = 1005, music = 5, linked = 1 },
        { id = 7, name_id = 1007, music = 7 },
    }
    local lines = {}
    for _, map in maps do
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

local function listed(status, version)
    for _, kept in status.versions do
        if kept.version == version then
            return true
        end
    end
    return false
end

local first = content.status()
assert_eq(listed(first, first.version), true, "the version the script starts on is kept")
local last = nil
for music = 11, 18 do
    last = content.edit({ ["maps/maps.toml"] = maps_file(music) })
    assert_eq(last.result, "applied", "commit " .. music)
end
local status = content.status()
local retained = 0
for _, kept in status.versions do
    if kept.retained then
        retained += 1
    end
end
assert_eq(retained, 8, "eight kept")
assert_eq(status.versions[1].version, last.version, "the newest first")
assert_eq(listed(status, first.version), false, "the start's version is released")
local refused = content.rollback(first.version)
assert_eq({ refused.result, refused.version }, { "refused", last.version }, "it cannot be brought back")
