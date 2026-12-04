-- Each kind of source changes the character window (docs/spec/stats/api.md §2): a worn item, its rarity, a shell
-- line, carved runes, a cellon line, a tattoo. Each change rebuilds the sheet and sends what changed of the window:
-- `sc` for attacks and defences, `stat` for the HP and MP maxima (a game master of level 10 changes its own gear by
-- command).
local k = quick_login("smith")
local function command(name, args)
    args.player = "Smith"
    return world.command(name, args)
end
local base = k:stats().window.main.min

-- An item put on: the sword (20-28, hit 20, crit 4 % / 70 %).
local sword = world.create_item("Smith", 1)
assert_eq({ sword.pocket, sword.slot }, { "equipment", 0 }, "into the equipment pocket")
k:read_until("ivn")
k:send("wear 0 0")
assert_eq(k:expect("sc").words[3], tostring(base + 20), "the sword's 20 on the main attack")

-- A shell line: enhanced damage 90 on the worn sword (a C line of a level-100 shell).
command("item.shell", { slot = "main", action = "set", grade = "c", level = 100, lines = "enhanced_damage:90" })
assert_eq(k:expect_next("equip").words[1], "0", "the equipment window again")
assert_eq(k:expect_next("sc").words[3], tostring(base + 20 + 90), "+90 damage")

-- A shell line kept apart: damage against plants is conditional, never in the window.
command("item.shell", { slot = "main", action = "set", grade = "c", level = 100, lines = "vs_plant:9" })
k:expect_next("equip")
assert_eq(k:expect_next("sc").words[3], tostring(base + 20), "the +90 gone")
local conditional = k:stats().conditional
assert_eq(#conditional, 1, "one conditional bonus")
assert_eq(conditional[1].condition.kind, "target.plant", "against plants")
assert_eq(conditional[1].source.part.kind, "shell", "from the shell")

-- Carved runes: level 2 draws two plain lines of the weapon's runes (the shard's generator).
local runes = command("item.runes", { slot = "main", level = "2" })
assert_eq(runes.runes.level, 2, "carved to level 2")
k:expect_next("equip")
k:expect_next("sc")

-- A tattoo: skill 700 (3.1: attack +10).
command("player.tattoo", { skill = "700", level = 1 })
local before = k:stats().window.main.min
local after = k:expect_next("sc")
assert_eq(after.words[3], tostring(before), "the tattoo's attack in the window")

-- A cellon line on a worn ring: HP +200 (option 0) changes the maxima (`stat`), not `sc`.
local ring = world.create_item("Smith", 30)
k:read_until("ivn")
k:send("wear " .. ring.slot .. " 0")
-- The ring's own effect (3.1: attack +5) shows at once.
k:read_until("sc")
command("item.cellon", { slot = "ring", option = "0", value = 200 })
k:expect_next("equip")
local hp = k:stats().window.hp_max
assert_eq(k:expect_next("stat").words[2], tostring(hp), "HP +200: " .. hp)
k:expect_none("sc")

-- Rarity: a rarity-7 sword rolls its bonus (the shard's generator) and adds it to the weapon's own numbers.
local rare = world.create_item("Smith", 1, 1, 7)
assert_eq(rare.values.rarity, 7, "rarity 7")
assert_eq(rare.values.bonus.min_damage ~= nil, true, "a damage bonus rolled")
k:read_until("ivn")
k:send("wear " .. rare.slot .. " 0")
local rarer = k:expect("sc")
assert_eq(rarer.words[3], tostring(k:stats().window.main.min), "the bonus on the main attack")
