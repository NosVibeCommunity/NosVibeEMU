-- `$reload` in game (`content.apply`'s alias; docs/spec/toolkit/commands.md §7): an administrator commits the
-- staged plan from the `$` line, parsed and checked as MCP's call (council P3B r2, W8); a game master, below the
-- command's role, gets nothing and nothing changes.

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

local root = quick_login("root")
local keeper = quick_login("keeper")
local plan = content.plan({ ["maps/maps.toml"] = maps_file(21) })
assert_eq(plan.result, "planned", "planned")

keeper:send("$reload plan=" .. plan.plan)
keeper:expect_none("say")
assert_eq(content.status().version, plan.previous, "a game master cannot apply")

root:send("$reload plan=x")
local usage = root:expect("say")
assert_eq(usage.color, 11, "a plan that is not a number is refused")
assert_eq(usage.message, "reload: `plan` takes a whole number", "why, with the name typed")
assert_eq(root:expect("say").message, "Usage: $reload [plan] [full]", "then the usage")
assert_eq(content.status().version, plan.previous, "nothing changed")

root:send("$reload plan=" .. plan.plan)
assert_eq(root:expect("say").color, 12, "answered as a command's answer")
local status = content.status()
assert_eq({ status.version, status.digest }, { plan.version, plan.digest }, "the plan shown is committed")
