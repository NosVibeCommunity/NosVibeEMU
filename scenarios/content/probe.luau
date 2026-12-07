-- The live probe of reload (docs/spec/content/reload.md §7, plan D47; the simulator's is testkit::probe): one change
-- per part of the content (and a map removed with a player on it) laid over and applied as an operator would
-- (`content.overlay`, `content.apply`), then rolled back (`content.rollback`). Each is checked the same way: every
-- shard settled and ran every reconcile item it queued, the server-side checkers agree (`content.check`), and every
-- client's model of what it was sent (its cell, speed, client map and the portals drawn) agrees with the server and
-- the version; again after the standard activity. Probe players: on the town (standing on the square, walking onto it,
-- an invisible game master on it, one on a portal), on its twin, and on channel 2 in the town, the field and the
-- corridor.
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

-- The synthetic world settings (synthetic-content/world.toml), with `speeds` (class → base speed) and `cooldown_ms`
-- in place of its own when given.
local function world_file(speeds, cooldown_ms)
    speeds = speeds or {}
    local function speed(class, default)
        return class .. " = " .. (speeds[class] or default)
    end
    return table.concat({
        "[start]",
        "map = 1",
        "x = 12",
        "y = 6",
        "radius = 2",
        "",
        "[[start.items]]",
        'class = "adventurer"',
        "item = 1",
        "worn = true",
        "",
        "[[start.items]]",
        'class = "adventurer"',
        "item = 12",
        "worn = true",
        "",
        "[[start.items]]",
        'class = "adventurer"',
        "item = 8",
        "worn = true",
        "",
        "[[start.items]]",
        'class = "adventurer"',
        "item = 1002",
        "amount = 6",
        "",
        "[[start.items]]",
        'class = "martial_artist"',
        "item = 901",
        "",
        "[start.skills]",
        "adventurer = [200, 201]",
        "",
        "[safe]",
        "map = 4",
        "x = 3",
        "y = 3",
        "",
        "[base_speed]",
        speed("adventurer", 14),
        speed("swordsman", 14),
        speed("archer", 15),
        speed("mage", 13),
        speed("martial_artist", 14),
        "",
        "[walk]",
        "base_distance = 5",
        "distance_per_10_speed = 4",
        "vehicle_margin = 3",
        "cell_ms_at_speed_1 = 2500",
        "",
        "[portals]",
        "cooldown_ms = " .. (cooldown_ms or 2000),
        "reach = 1",
        "",
        "[maps]",
        "idle_seconds = 300",
        "",
        "[saves]",
        "interval_seconds = 300",
        "",
        "[economy]",
        "npc_reach = 5",
        "max_gold = 1000000000",
        "sell_divisor = 20",
        "durable_retry_ms = 10000",
        "tax = [{ dignity = -200, percent = 110 }, { dignity = -400, percent = 120 }, { dignity = -600, percent = 150 }, { dignity = -800, percent = 150 }]",
        "",
        "[[respawn]]",
        "maps = [1]",
        "map = 1",
        "x = 12",
        "y = 6",
        "radius = 1",
        "ask = false",
        "percent = 50",
        "",
        "[[respawn]]",
        "maps = [2]",
        "map = 1",
        "x = 12",
        "y = 6",
        "radius = 1",
        "",
    }, "\n")
end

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

-- The town's grid (synthetic-content/drawings/1.txt) with `cells` blocked.
local function town(cells)
    local rows = {
        "########################",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "########################",
    }
    for _, cell in cells do
        local x, y = cell[1], cell[2]
        local row = rows[y + 1]
        rows[y + 1] = string.sub(row, 1, x) .. "#" .. string.sub(row, x + 2)
    end
    return table.concat(rows, "\n") .. "\n"
end

-- What the world runs, as the script laid it over: every client model is checked against it.
local current = {
    maps = synthetic_maps(),
    portals = synthetic_portals(),
    speeds = { adventurer = 14, martial_artist = 14 },
}

-- The probe players and their client models: where each stands, its speed, the client map it draws, its music and
-- the portals it drew (by portal), from what it was sent.
local players = {}
local function model_read(entry, packet)
    local model, id = entry.model, entry.client.id
    local header = packet.header
    if header == "at" and packet.character == id then
        model.drawn, model.x, model.y, model.music, model.gps = packet.map, packet.x, packet.y, packet.music, {}
    elseif header == "tp" and packet.id == id then
        model.x, model.y = packet.x, packet.y
    elseif header == "cond" and packet.id == id then
        model.speed = packet.speed
    elseif header == "mapclear" then
        model.gps = {}
    elseif header == "gp" then
        model.gps[packet.portal] = { packet.x, packet.y, packet.destination, packet.portal, packet.disabled }
    end
end

local function add(client, class)
    local entry = { client = client, class = class, model = { gps = {} } }
    for _, packet in client.join do
        model_read(entry, packet)
    end
    table.insert(players, entry)
    return entry
end

-- Reads everything the client was sent up to now: it sits down and stands up (two `rest` entries, answered to it in
-- order after everything before), and the model reads every packet up to its standing up.
local function sync(entry)
    local client = entry.client
    client:send("rest 2 1 " .. client.id .. " 1 " .. client.id)
    local stood = false
    while not stood do
        for _, packet in client:read_until("rest") do
            model_read(entry, packet)
            if packet.header == "rest" and packet.id == client.id and not packet.sitting then
                stood = true
            end
        end
    end
end

local function map_of(id)
    for _, map in current.maps do
        if map.id == id then
            return map
        end
    end
    return nil
end

-- The world agrees with the version, and every client with the world.
local function check_world(label)
    assert_eq(content.check().violations, {}, label .. ": the checkers")
    assert_eq(#world.players(), #players, label .. ": nobody left")
    for _, entry in players do
        sync(entry)
        local name, model = entry.client.name, entry.model
        local seen = world.player(name)
        local map = map_of(seen.map)
        assert_eq(map ~= nil, true, label .. ": " .. name .. " is on a map of the version")
        assert_eq({ model.x, model.y }, { seen.x, seen.y }, label .. ": " .. name .. "'s cell")
        assert_eq({ model.speed, seen.speed }, { current.speeds[entry.class], current.speeds[entry.class] },
            label .. ": " .. name .. "'s speed")
        assert_eq(model.drawn, map.client_map or map.id, label .. ": " .. name .. "'s client map")
        local drawn = {}
        for _, gp in model.gps do
            table.insert(drawn, gp)
        end
        table.sort(drawn, function(a, b)
            return a[4] < b[4]
        end)
        assert_eq(drawn, gps_of(current.portals, seen.map), label .. ": the portals " .. name .. " drew")
    end
end

-- Every shard took the change and ran each reconcile item it queued.
local function check_report(report, label)
    assert_eq(report.result, "applied", label .. ": applied")
    for _, shard in report.shards do
        assert_eq({ shard.state, shard.faults, shard.stale }, { "settled", 0, 0 }, label .. ": shard " .. shard.shard)
        for _, item in shard.items do
            assert_eq(item.ran, item.queued, label .. ": " .. item.system .. " ran its items")
        end
    end
end

-- The standard activity: time passes the portal cooldown, then every player walks one cell east (a walk the grid
-- refuses is answered with `tp`, which the model reads).
local function activity()
    time.advance(2000)
    for _, entry in players do
        local model = entry.model
        model.x = model.x + 1
        entry.client:send("walk " .. model.x .. " " .. model.y .. " 0 " .. model.speed)
    end
end

local ada = add(quick_login("ada", { map = 1, x = 10, y = 11 }), "adventurer")
local bo = add(quick_login("bo", { map = 1, x = 12, y = 9 }), "martial_artist")
local keeper = add(quick_login("keeper", { map = 1, x = 11, y = 12 }), "adventurer")
local dee = add(quick_login("dee", { map = 1, x = 22, y = 6 }), "adventurer")
local cy = add(quick_login("cy", { map = 5, x = 10, y = 11 }), "adventurer")
local eve = add(quick_login("eve", { channel = 2 }), "adventurer")
local fin = add(quick_login("fin", { channel = 2 }), "martial_artist")
local gus = add(quick_login("gus", { channel = 2 }), "adventurer")
world.invisible("Keeper", true)
bo.client:send("walk 10 10 0 14")
bo.model.x, bo.model.y = 10, 10
local start = content.status()
check_world("start")

-- One case: the change, checked; the activity, checked; then the rollback to the version before, checked the same.
local function case(name, files, after)
    local before = content.status()
    local changed = content.edit(files)
    check_report(changed, name)
    check_world(name .. ", after the reconcile")
    if after then
        after()
    end
    activity()
    check_world(name .. ", after the activity")
    current.maps, current.portals = synthetic_maps(), synthetic_portals()
    current.speeds = { adventurer = 14, martial_artist = 14 }
    local back = content.rollback(before.version)
    check_report(back, name .. ", rollback")
    assert_eq(back.digest, before.digest, name .. ", rollback: the version before")
    content.reset()
    check_world(name .. ", after the rollback")
end

-- MapGrid: the square blocked on the town's grid (the town and its twin), and the field drawn as client map 6.
current.maps[2].client_map = 6
case("map grid", {
    ["grids/1.txt"] = town({
        { 9, 10 },
        { 10, 10 },
        { 11, 10 },
        { 9, 11 },
        { 10, 11 },
        { 11, 11 },
        { 9, 12 },
        { 10, 12 },
        { 11, 12 },
    }),
    ["maps/maps.toml"] = maps_file(current.maps),
})

-- MapAttributes: the town's music, seen at the next map join.
current.maps[1].music = 9
case("map attributes", { ["maps/maps.toml"] = maps_file(current.maps) }, function()
    world.teleport("Ada", 1, ada.model.x, ada.model.y)
    sync(ada)
    assert_eq(ada.model.music, 9, "map attributes: the new music at the next join")
end)

-- Portals: one added, the first moved, the second disabled.
table.insert(current.portals, { id = 8, map = 1, x = 20, y = 12, to_map = 2, to_x = 5, to_y = 5 })
current.portals[1].y = 7
current.portals[2].disabled = true
case("portals", { ["portals/portals.toml"] = portals_file(current.portals) })

-- WorldSettings: the portal cooldown. Nothing is sent.
case("world settings", { ["world.toml"] = world_file(nil, 5000) })

-- BaseSpeed: the martial artists'.
current.speeds.martial_artist = 20
case("base speed", { ["world.toml"] = world_file({ martial_artist = 20 }) })

-- A map removed with a player on it: the corridor, with its portals.
table.remove(current.maps, 3)
local kept = {}
for _, portal in current.portals do
    if portal.map ~= 3 and portal.to_map ~= 3 then
        table.insert(kept, portal)
    end
end
current.portals = kept
case("map removed", { ["maps/maps.toml"] = maps_file(current.maps), ["portals/portals.toml"] = portals_file(kept) }, function()
    assert_eq(world.player("Gus").map, 4, "map removed: Gus is in the safe room")
end)

local finish = content.status()
assert_eq(finish.digest, start.digest, "the probe ends on the content it started on")

-- Every player leaves and every map it opened idles out: the probe leaves the world as it found it (a later script
-- counts the town's instances).
for _, entry in players do
    entry.client:leave()
end
time.advance(300000)
assert_eq(world.maps(), {}, "no map left open")
