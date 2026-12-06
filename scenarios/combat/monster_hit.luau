-- A monster's attack (docs/spec/combat/hits.md §4): a monster of kind 1 spawned next to the brawler engages it and
-- hits it with its basic attack (skill 0, hit animation 11) through the damage pipeline; the brawler's `stat`
-- follows. The monster is killed at the end.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
local foe = world.command("monster.spawn", { vnum = 1, player = "Brawler" }).monsters[1].id
b:received()
wait(6000)
local hit
for _, packet in b:received() do
    if packet.header == "su" and packet.words[1] == "3" and hit == nil then
        hit = packet
    end
end
assert_eq(hit ~= nil, true, "the monster hit")
assert_eq({ hit.words[2], hit.words[3], hit.words[4], hit.words[5], hit.words[7] },
    { tostring(foe), "1", tostring(b.id), "0", "11" }, "its basic attack on the brawler")
world.command("monster.kill", { radius = 5, player = "Brawler" })
