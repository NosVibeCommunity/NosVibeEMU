-- What a buff keeps (docs/spec/combat/buffs.md §5): card 6 (`saved`: +100 maximum HP for an hour) survives a death
-- and a relog with its time left; card 4 (attack +10) does neither.
local b = quick_login("brawler")
b:received()
world.command("buff.apply", { card = 6, player = "Brawler" })
world.command("buff.apply", { card = 4, player = "Brawler" })
assert_eq(b:stats("hp.max.flat").stats[1].total, 100, "card 6 on the sheet")
b:received()

-- A death: card 4 ends, card 6 stays.
b:send("$die")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.4.0 1", "card 4 ends at death")
b:expect_none("bf")
time.advance(60000)
b:received()
b:leave()

-- The next entry starts card 6 again with the time it had left (an hour less the minute).
local again = login("brawler")
assert_eq(find(again.join, "bf").line, "bf 1 " .. b.id .. " 0.6.35400 1", "card 6 with its time left")
assert_eq(again:stats("hp.max.flat").stats[1].total, 100, "on the sheet again")
assert_eq(again:stats("attack.flat.all").stats[1].sources, {}, "card 4 did not come back")
