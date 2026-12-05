-- Nobody near: the moving monsters wander within the wander radius of their spawn (3 cells on the synthetic content)
-- at their own speed (10), the standing one (placement 3) never moves, the walking NPC wanders around its cell at its
-- speed (4), and nobody is noticed (docs/spec/monsters/ai.md §2, §6).
-- The map tick runs every 100 ms; a jump of the clock runs one tick (time.advance), so time passes tick by tick.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local cy = quick_login("cy", { map = 2, x = 2, y = 18 })
local spawns = { [1] = { 15, 8 }, [2] = { 20, 15 }, [4] = { 16, 1 } }
wait(20000)
local walked = { [1] = 0, [2] = 0, [4] = 0 }
for _, packet in cy:received() do
    assert_eq(packet.header == "eff", false, "nobody is noticed")
    if packet.header == "mv" then
        local home = spawns[packet.id]
        assert_eq(home ~= nil, true, "only a moving monster or the NPC walks")
        assert_eq(math.abs(packet.x - home[1]) <= 3 and math.abs(packet.y - home[2]) <= 3, true, "near its spawn")
        assert_eq(packet.speed, if packet.kind == 2 then 4 else 10, "its own speed")
        walked[packet.id] += 1
    end
end
assert_eq({ walked[1] > 0, walked[2] > 0, walked[4] > 0 }, { true, true, true }, "each of them walked")
