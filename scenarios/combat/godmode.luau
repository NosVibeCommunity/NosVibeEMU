-- God mode (`player.godmode`, `$godmode`; D175, docs/spec/combat/hits.md §2): a game master override; while on, the
-- damage path takes nothing from the player: a monster's hit is shown with no damage and the HP stay; `$die` is
-- refused; off again, hits land. Not saved. The monster is killed at the end (`$butcher`).
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
b:received()

b:send("$godmode")
assert_eq(b:expect("say").color, 12, "on, green")
assert_eq(world.command("player.godmode", { state = "on", player = "Brawler" }).god_mode, true, "on stays on")
local hp = world.player("Brawler").hp

-- On map 2, standing on a monster that does not move: on a live server shared with other scripts nothing leaves this
-- map's monster behind to wander into another script's town (the end's `$butcher` reaches it).
world.teleport("Brawler", 2, 2, 18)
b:expect_join()
local spawned = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1]
world.teleport("Brawler", 2, spawned.x, spawned.y)
b:received()
wait(6000)
local hits = 0
for _, packet in b:received() do
    if packet.header == "su" and packet.words[1] == "3" and packet.words[4] == tostring(b.id) then
        hits += 1
        assert_eq(packet.words[13], "0", "shown with no damage")
    end
end
assert_eq(hits > 0, true, "the monster hit")
assert_eq(world.player("Brawler").hp, hp, "no HP lost")

b:send("$die")
assert_eq(b:expect("say").color, 11, "a god cannot die by command")

-- Off: the next hits take HP.
local off = world.command("player.godmode", { player = "Brawler" })
assert_eq(off.god_mode, false, "toggled off")
wait(6000)
assert_eq(world.player("Brawler").hp < hp, true, "hits land again")
b:send("$butcher 5")
assert_eq(b:expect("say").color, 12, "the monster killed")
