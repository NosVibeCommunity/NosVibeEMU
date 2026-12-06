-- Regeneration (docs/spec/combat/hits.md §6): with the synthetic `[regeneration]`, a level-1 adventurer below its
-- maximum gets 60 % of 20 HP and 8 MP every 2 s standing, and all of it every second sitting; `stat` each time.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
b:send("$die")
wait(1600)
b:expect("dlg")
b:send("revival 1")
b:expect_join()
b:received()
-- 1 HP and 1 MP in the town. The waits run a little past each deadline: a deadline lands on the map tick at or
-- after it, and a live server's ticks need not fall on the scenario's hundreds.
wait(2100)
local stat = b:expect("stat")
assert_eq({ stat.words[1], stat.words[3] }, { "13", "5" }, "standing: 12 HP and 4 MP")
b:send("rest 1 1 " .. b.id)
b:received()
wait(2000)
local last
for _, packet in b:received() do
    if packet.header == "stat" then
        last = packet
    end
end
assert_eq(tonumber(last.words[1]) > 13, true, "sitting regenerates")
