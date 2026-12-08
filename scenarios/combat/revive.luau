-- Death and each revival (docs/spec/combat/death.md): the synthetic `[revive]` offers the dialog 1.5 s after death,
-- forces the revival at the save point after 20 s, is free up to level 3, else costs 2 of item 1003 for 40 % of the
-- maxima. The field's save point is the town's (12, 6) with the dialog and 1 HP and MP; the town's own revives
-- without a dialog, with half the maxima.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
-- The waits run a little past each deadline: a deadline lands on the map tick at or after it, and a live server's
-- ticks need not fall on the scenario's hundreds.
local function near(packet, x, y)
    return math.abs(packet.x - x) <= 1 and math.abs(packet.y - y) <= 1
end
-- The next packet with `header`, past only the walks of others: the field's own NPC wanders round its cell, and on a
-- live server its `mv` can come between two packets this script orders (council R1-15). Anything else in between
-- fails, as `expect_next` does.
local function next_of(client, header)
    local got = client:read_until(header)
    for i = 1, #got - 1 do
        assert_eq(got[i].header, "mv", "only a walk before " .. header .. ": " .. got[i].line)
    end
    return got[#got]
end

-- In the town: no dialog; 1.5 s after death, at the save point with half the maxima.
local b = quick_login("brawler", { map = 1, x = 10, y = 6 })
b:send("$die")
assert_eq(b:expect("die").line, "die 1 " .. b.id .. " 1 " .. b.id, "dead, by nobody")
b:send("walk 9 6 0 11")
b:expect_none("mv")
wait(1600)
local revived = b:read_until("revive")
for _, packet in revived do
    assert_eq(packet.header == "dlg", false, "no dialog in the town")
end
assert_eq(find(revived, "revive").line, "revive 1 " .. b.id .. " 0", "revived")
local stat = b:expect("stat")
assert_eq(tonumber(stat.words[1]), tonumber(stat.words[2]) // 2, "half the HP")
assert_eq(near(b:expect("tp"), 12, 6), true, "at the save point")

-- In the field: the dialog; paying is free at level 1: in place with full HP and MP.
world.teleport("Brawler", 2, 2, 18)
b:expect_join()
b:send("$die")
b:expect("die")
wait(1600)
assert_eq(b:expect("dlg").line, "dlg #revival^0 #revival^1 Do you want to revive? It will be free until level 3.",
    "the dialog")
b:send("revival 0")
assert_eq(next_of(b, "revive").line, "revive 1 " .. b.id .. " 0", "in place")
stat = next_of(b, "stat")
assert_eq({ stat.words[1], stat.words[3] }, { stat.words[2], stat.words[4] }, "full HP and MP")
b:send("revival 0")
b:expect_none("revive")

-- Not paying: at the save point in the town, a map change, 1 HP and 1 MP.
b:send("$die")
wait(1600)
b:expect("dlg")
b:send("revival 1")
b:expect("revive")
local join = b:expect_join()
assert_eq(find(join, "at").map, 1, "the town")
assert_eq(find(join, "stat").words[1], "1", "1 HP")

-- No answer: the forced revival 20 s after death, at the save point.
world.teleport("Brawler", 2, 2, 18)
b:expect_join()
b:send("$die")
wait(1600)
b:expect("dlg")
wait(18500)
b:expect("revive")
assert_eq(find(b:expect_join(), "at").map, 1, "forced to the town")

-- Above the free level: 2 of item 1003 pay for 40 % in place; the stack of 3 keeps 1.
local v = quick_login("veteran")
v:send("$die")
wait(1600)
assert_eq(v:expect("dlg").line, "dlg #revival^0 #revival^1 Do you want to revive? It will cost you 2 Seeds of Power",
    "the paid dialog")
v:send("revival 0")
assert_eq(next_of(v, "ivn").line, "ivn 1 0.1003.1.0", "two paid")
next_of(v, "revive")
stat = next_of(v, "stat")
assert_eq(tonumber(stat.words[1]), tonumber(stat.words[2]) * 40 // 100, "40 % of the HP")
-- Again, with one left: it cannot pay, so it revives at the save point.
v:send("$die")
wait(1600)
v:expect("dlg")
v:send("revival 0")
v:expect("revive")
assert_eq(find(v:expect_join(), "at").map, 1, "at the save point without the price")
