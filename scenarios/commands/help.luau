-- `$help` (docs/spec/toolkit/commands.md §6a, decision D172): a player, a game master and an administrator each see
-- the commands their role allows, by topic; `$help <command>` shows one command's usage, other names and role,
-- `$help <topic> [page]` one topic's commands a page at a time; a command above the caller's role answers as one that
-- does not exist.
local ada = quick_login("ada")
local keeper = quick_login("keeper")
local root = quick_login("root")

-- Every line of `$help`: the head says how many commands follow, each listed once on the topics' lines.
local function help(client)
    client:send("$help")
    local head = client:expect("say")
    assert_eq(head.color, 12, "answered green")
    local total = tonumber(string.match(head.message, "^Your commands %((%d+)%);"))
    local names = {}
    while #names < total do
        local line = client:expect("say").message
        local listed = string.gsub(line, "^%a+: ", "")
        for name in string.gmatch(listed, "[^, ]+") do
            table.insert(names, name)
        end
    end
    return names
end

local function has(names, wanted)
    return table.find(names, wanted) ~= nil
end

local player = help(ada)
assert_eq({ has(player, "help"), has(player, "unstuck") }, { true, true }, "a player has help and unstuck")
assert_eq({ has(player, "teleport"), has(player, "kick"), has(player, "goto") }, { false, false, false }, "and no game master's")

local gm = help(keeper)
assert_eq({ has(gm, "teleport"), has(gm, "goto"), has(gm, "kick"), has(gm, "pos") }, { true, true, true, true }, "a game master's")
assert_eq(has(gm, "reload"), false, "not an administrator's")
assert_eq(#gm > #player, true, "more than a player's")

local admin = help(root)
assert_eq(has(admin, "reload"), true, "an administrator's")
assert_eq(#admin > #gm, true, "more than a game master's")

-- One command, by an alias, without case: usage, summary, the other names and the role, a line per parameter.
keeper:send("$help TP")
assert_eq(keeper:expect("say").message, "$tp [map] [x] [y] [player]", "the usage with the alias typed")
local line = keeper:expect("say").message
while string.sub(line, 1, 7) ~= "player:" do
    if string.sub(line, 1, 6) == "Also: " then
        assert_eq(line, "Also: teleport, go, player.teleport. Role: gm.", "its other names and role")
    end
    line = keeper:expect("say").message
end
keeper:send("$help unstuck")
local usage = keeper:expect("say")
assert_eq({ usage.color, usage.message }, { 12, "$unstuck" }, "a command without parameters")
assert_eq(keeper:expect("say").message, "Loads your map again where you stand (30 s after a map change; not while trading).")
assert_eq(keeper:expect("say").message, "Also: player.unstuck. Role: player.", "its other names and role")

-- One topic.
keeper:send("$help world")
assert_eq(string.match(keeper:expect("say").message, "^World %(%d+%):$") ~= nil, true, "the topic's head")
local listed = keeper:expect("say").message
assert_eq(string.sub(listed, 1, 1), "$", "then a line per command: its usage and summary")
keeper:received()

-- A topic longer than a page: 18 commands a page, the last line naming the next page's line, followed to the end.
root:received()
local seen = {}
local line = "$help character"
local pages = 0
while line ~= nil do
    root:send(line)
    pages += 1
    local head = root:expect("say").message
    local total, shown, count = string.match(head, "^Character %((%d+), page (%d+) of (%d+)%):$")
    assert_eq({ tonumber(shown), total ~= nil }, { pages, true }, head)
    line = nil
    while true do
        local said = root:expect("say").message
        local next_line = string.match(said, "^%.%.%. %d+ more: (%$help character %d+)$")
        if next_line ~= nil then
            line = next_line
            break
        end
        table.insert(seen, string.match(said, "^%$(%S+)"))
        if #seen == tonumber(total) then
            break
        end
    end
    if line == nil then
        assert_eq({ #seen, pages }, { tonumber(total), tonumber(count) }, "every command, on every page")
    end
end
assert_eq({ has(seen, "speed"), has(seen, "zoom") }, { true, true }, "the last ones too")

-- Above the role, unknown, or a topic without one of the caller's commands: the same red line.
for _, word in { "tp", "nosuch", "accounts" } do
    ada:send("$help " .. word)
    local refused = ada:expect("say")
    assert_eq({ refused.color, refused.message }, { 11, "help: no command " .. word }, word)
end
