-- A class's base speed changed (docs/spec/content/reload.md §5, "BaseSpeed"; movement.md §7): the engine's speed
-- reconciler gives every player of the class the new speed and tells it (`cond`); the others see it in its next walk.
setup({ channels = 2 })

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

local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")

-- The martial artists' base speed goes from 14 to 20: Bo (a martial artist) is told (`cond`); Ada (an adventurer)
-- is not, and sees the new speed in Bo's next walk.
local report = content.edit({ ["world.toml"] = world_file({ martial_artist = 20 }) })
assert_eq(report.result, "applied", "the speed changes")
assert_eq(report.diff.parts.base_speed.classes, { "MartialArtist" }, "one class")
local changes = {}
for _, shard in report.impact do
    for _, character in shard.speed_changes do
        table.insert(changes, character)
    end
end
assert_eq(changes, { bo.id }, "the dry run names Bo")
-- The rebuild cuts Bo's stored MP to its maximum, first shown here (PR #12, P1).
assert_eq(bo:expect_next("stat").line, "stat 9801 11713 2722 2722 0 66816", "Bo's MP cut to its maximum")
local cond = bo:expect_next("cond")
assert_eq({ cond.id, cond.speed }, { bo.id, 20 }, "Bo's new speed")
ada:expect_none("cond")
assert_eq(world.player("Bo").speed, 20, "the server has it")

bo:send("walk 16 6 0 20")
assert_eq(bo:expect("cond").speed, 20, "the walk is checked at the new speed")
assert_eq(ada:expect("mv").speed, 20, "Ada sees it")
assert_eq(content.check().violations, {}, "every speed is its class's")
