-- HP and MP set by a game master (`player.hp` `$sethp`, `player.mp` `$setmp`; docs/spec/combat/hits.md §3): `stat`
-- at once; the HP 1 to the maximum (0 is `$die`'s), the MP 0 to the maximum; refused, red, outside.
local b = quick_login("brawler")
b:received()

b:send("$sethp 7")
local stat = b:expect("stat")
assert_eq(stat.words[1], "7", "7 HP")
assert_eq(b:expect("say").color, 12)
local answer = world.command("player.mp", { mp = "3", player = "Brawler" })
assert_eq({ answer.player, answer.mp }, { "Brawler", 3 })
assert_eq(b:expect("stat").words[3], "3", "3 MP")

b:send("$sethp 0")
assert_eq(b:expect("say").color, 11, "0 HP refused")
local ok = pcall(world.command, "player.hp", { hp = tostring(answer.mp_max * 1000 + 100000), player = "Brawler" })
assert_eq(ok, false, "above the maximum refused")
world.command("player.heal", { player = "Brawler" })
