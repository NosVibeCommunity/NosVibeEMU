-- Giving up and going home (docs/spec/monsters/ai.md §4): monster 1 chases Cy; Cy leaves the field, so the monster's
-- target is gone: it walks back to its spawn (15, 8) at its chase speed, which Eve, far away on the field, sees.
-- The map tick runs every 100 ms; a jump of the clock runs one tick (time.advance), so time passes tick by tick.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local eve = quick_login("eve", { map = 2, x = 2, y = 18 })
-- A live server keeps the field between scenarios: monster 1 may still be on its way home from an earlier one, and a
-- monster that notices a player on its way home shows no mark (ai.md §3). Eve, far away, wakes the field; by the time
-- Cy comes, it is home.
wait(3000)
local cy = quick_login("cy", { map = 2, x = 13, y = 9 })
wait(3000)
assert_eq(cy:expect("eff").id, 1, "monster 1 noticed Cy")
world.teleport("Cy", 1, 12, 6)
eve:received()
wait(6000)
local home = false
for _, packet in eve:received() do
    if packet.header == "mv" and packet.kind == 3 and packet.id == 1 and not home then
        assert_eq(packet.speed, 12, "home at its chase speed")
        home = packet.x == 15 and packet.y == 8
    end
end
assert_eq(home, true, "back on its spawn")
