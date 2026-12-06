-- Aggro and a chase around a wall (docs/spec/monsters/ai.md §3–§5): monster 1 (spawn (15, 8), notice range 5) notices
-- Cy on (13, 9) and shows it the mark; Cy is put on (9, 5), behind the wall of column 11 (rows 3 to 6, and row 3 from
-- column 6): the monster walks around it at its chase speed (12), never through a wall, and ends next to Cy.
-- The map tick runs every 100 ms; a jump of the clock runs one tick (time.advance), so time passes tick by tick.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local cy = quick_login("cy", { map = 2, x = 13, y = 9 })
wait(1000)
local mark = cy:expect("eff")
assert_eq({ mark.kind, mark.id, mark.effect }, { 3, 1, 5000 }, "monster 1 noticed Cy")
world.teleport("Cy", 2, 9, 5)
-- The monster hits Cy once it reaches it (combat, task 5.6): Cy is healed every second so that it lives through the
-- chase whatever the rolls (a dead Cy is no target).
for _ = 1, 8 do
    wait(1000)
    world.command("player.heal", { player = "Cy" })
end
local function wall(x, y)
    return (x == 11 and y >= 3 and y <= 6) or (y == 3 and x >= 6 and x <= 11)
end
local last
for _, packet in cy:received() do
    if packet.header == "mv" and packet.kind == 3 and packet.id == 1 then
        assert_eq(wall(packet.x, packet.y), false, "never on the wall")
        assert_eq(packet.speed, 12, "chasing at 125 %")
        last = packet
    end
end
assert_eq(last ~= nil, true, "it chased")
assert_eq(math.abs(last.x - 9) <= 1 and math.abs(last.y - 5) <= 1, true, "next to Cy")
