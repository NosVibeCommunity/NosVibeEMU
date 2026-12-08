-- Cooldowns reset by a game master (`skill.reset_cooldowns`, `$sr`; docs/spec/combat/skills.md §5): every running
-- cooldown ends at once with its `sr`; nothing cooling, nothing sent.
local b = quick_login("brawler")
b:send("$skill 200")
b:expect("say")
local spawned = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1]
world.teleport("Brawler", 2, spawned.x, spawned.y)
b:received()
b:send("u_s 0 3 " .. spawned.id)
b:expect("su")
b:send("u_s 0 3 " .. spawned.id)
assert_eq(b:expect_next("cancel").line, "cancel 0 0 1", "cooling down")

b:send("$sr")
assert_eq(b:expect("sr").line, "sr 0", "ready at once")
assert_eq(b:expect("say").color, 12)
assert_eq(world.command("skill.reset_cooldowns", { player = "Brawler" }).skills, 0, "nothing cools now")
b:expect_none("sr")
world.command("monster.kill", { radius = 5, player = "Brawler" })
