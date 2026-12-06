-- A skill used (docs/spec/combat/skills.md §3–§5, hits.md §2): `cancel 0 0 1` for each refusal; `ct` then `su` on a
-- monster, the cooldown refused until `sr`; a cast time holds the hit back; an area skill hits around its caster;
-- `$kill` and the death of a monster (death.md §1). The monsters are spawned by command, never the field's own.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
for _, skill in { 200, 202, 203 } do
    b:send("$skill " .. skill)
    -- Live, a command's answer may come after the next send: each is waited for.
    b:expect("say")
end
b:received()

-- Refusals: no skill of cast ID 9; the brawler itself as the target of skill 200; a monster of the fixed race.
b:send("u_s 9 3 1")
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "no such skill")
b:send("u_s 0 1 " .. b.id)
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "not an enemy")
local stone = world.command("monster.spawn", { vnum = 2, player = "Brawler" }).monsters[1].id
b:received()
b:send("u_s 0 3 " .. stone)
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "the fixed race")
b:send("u_s 0 3 999")
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "no such monster")

-- Skill 200 (cast ID 0, cooldown 0.5 s) on a monster of kind 1 that stands still; the brawler goes onto its cell.
local spawned = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1]
local foe = spawned.id
world.teleport("Brawler", 2, spawned.x, spawned.y)
b:received()
b:send("u_s 0 3 " .. foe)
local cast = b:expect_next("ct")
assert_eq(cast.line, "ct 1 " .. b.id .. " 3 " .. foe .. " -1 -1 200", "the cast, no cast animation")
local hit = b:expect_next("su")
assert_eq({ hit.words[1], hit.words[3], hit.words[5], hit.words[6], hit.words[7], hit.words[8] },
    { "1", "3", "200", "5", "10", "4007" }, "the hit: skill, cooldown, animation, effect")
b:send("u_s 0 3 " .. foe)
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "cooling down")
wait(600)
assert_eq(b:expect("sr").line, "sr 0", "ready again")

-- Skill 203: a cast time of 1 s and 20 MP; `ct` with its cast animation, then the hit when the cast is over.
b:received()
b:send("u_s 3 3 " .. foe)
assert_eq(b:expect_next("ct").line, "ct 1 " .. b.id .. " 3 " .. foe .. " 21 4100 203", "its cast animation")
b:expect_none("su")
wait(1100)
-- The brawler's own hit (live, the monster's may come first).
local landed
for _, packet in b:received() do
    if packet.header == "su" and packet.words[1] == "1" and landed == nil then
        landed = packet
    end
end
assert_eq(landed ~= nil and landed.words[5], "203", "it landed")

-- Skill 202 is aimed at the brawler and hits the enemies within 3 cells: it shows on the brawler first (no damage,
-- mode -2), then on the monster, in an area's hit mode.
b:received()
b:send("u_s 2 1 " .. b.id)
-- (Live, the monster's own hits may come in between.)
local own, struck = nil, nil
for _ = 1, 10 do
    local packet = b:expect("su")
    if packet.words[1] == "1" and packet.words[3] == "1" then
        own = own or packet
    elseif packet.words[1] == "1" and packet.words[3] == "3" then
        struck = packet
        break
    end
end
assert_eq({ own.words[4], own.words[13], own.words[14] }, { tostring(b.id), "0", "-2" }, "on itself first")
assert_eq(struck.words[4], tostring(foe), "the monster")
local mode = tonumber(struck.words[14])
assert_eq(mode == 4 or mode == 5 or mode == 6, true, "an area's hit mode")

-- `$kill` takes the monsters' HP through the damage path: `die`, then they leave.
local killed = world.command("monster.kill", { radius = 5, player = "Brawler" }).killed
assert_eq(#killed, 2, "the monster and the stone")
local died = b:expect("die")
assert_eq({ died.words[1], died.words[3], died.words[4] }, { "3", "1", tostring(b.id) }, "killed by the brawler")
b:expect("out")
