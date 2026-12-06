-- A card on a player (docs/spec/combat/buffs.md §2–§4): `bf` when it lands with its time in tenths, its effects on
-- the sheet as a `buff` source (`stats.get`), the same card again starts over, a card of the group with a higher
-- level replaces it and a lower one does not land, and `bf` with time 0 when it runs out. The synthetic cards: 1
-- (group 1, level 1, attack −5, 5 s), 4 (group 1, level 2, attack +10, 5 s).
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
b:received()
local function attack()
    return b:stats("attack.flat.all").stats[1]
end
local before = attack().total

assert_eq(world.command("buff.apply", { card = 1, player = "Brawler" }).landing, "landed", "card 1 lands")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.1.50 1", "5 s, cast at level 1")
local stat = attack()
assert_eq(stat.total, before - 5, "attack −5")
assert_eq(stat.sources[#stat.sources].source, { kind = "buff", card = 1, level = 1, effect = 0 }, "its source")

wait(2000)
assert_eq(world.command("buff.apply", { card = 1, player = "Brawler" }).landing, "renewed", "the same card")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.1.50 1", "5 s again")

assert_eq(world.command("buff.apply", { card = 4, player = "Brawler" }).landing, "replaced", "a higher level")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.1.0 1", "card 1 ends")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.4.50 1", "card 4 runs")
assert_eq(attack().total, before + 10, "attack +10")
assert_eq(world.command("buff.apply", { card = 1, player = "Brawler" }).landing, "outranked", "a lower level")
b:expect_none("bf")

wait(5100)
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.4.0 1", "card 4 ran out")
assert_eq(attack().total, before, "the sheet as before")
