-- A card on a monster (docs/spec/combat/buffs.md §3, §4): its overlay joins its hits, and the target window (`st`)
-- lists it as `<card>.<caster level>`; it ends with its time. `$buff` from the game master's chat on itself.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
b:received()
local foe = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1].id
b:received()
assert_eq(world.command("buff.apply", { card = 4, monster = foe, player = "Brawler" }).landing, "landed", "on it")
b:expect_none("bf")
b:send("ncif 3 " .. foe)
local st = b:expect("st")
assert_eq(st.words[#st.words], "4.1", "card 4, cast at level 1")
wait(5100)
b:send("ncif 3 " .. foe)
local after = b:expect("st")
assert_eq(after.words[#after.words], "0", "it ran out")

b:send("$buff 4")
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.4.50 1", "on the game master")
-- Clean up the spawned monster so subsequent scenarios sharing the live server do not get hit by it.
world.command("monster.kill", { radius = 5, player = "Brawler" })
