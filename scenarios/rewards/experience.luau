-- Experience and levels (docs/spec/rewards/experience.md): a kill's experience to its killer with the low-level
-- multiplier, `lev` after it and the refill's effect; a level up from `player.xp` (`levelup`, the message, the effects,
-- full HP, `lev`); the penalty far above the monster; `player.level`; a relog keeps the levels and the experience.
local b = quick_login("brawler")
b:received()

-- Monster 1 (level 3, 12 experience, 4 job experience) killed at level 1: ×2 (synthetic `low_level`, `low_job`).
world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
world.command("monster.kill", { radius = 5, player = "Brawler" })
assert_eq(b:expect("eff").line, "eff 1 " .. b.id .. " 5", "the refill of a tenth of the bar")
assert_eq(b:expect("lev").line, "lev 1 24 1 8 100 40 0 2 0 0 10000 0", "24 of 100, job 8 of 40")

-- 76 more: level 2 (100 needed), nothing left over.
local gained = world.command("player.xp", { amount = 76, player = "Brawler" })
assert_eq({ gained.level, gained.level_xp }, { 2, 0 }, "level 2")
assert_eq(b:expect("levelup").line, "levelup " .. b.id)
assert_eq(b:expect("msg").line, "msg 0 Your level has been increased!")
assert_eq(b:expect("lev").line, "lev 2 0 1 8 250 40 0 2 0 0 10000 0")

-- Job experience: 32 more of an adventurer's 40 is job level 2.
gained = world.command("player.xp", { amount = 32, kind = "job", player = "Brawler" })
assert_eq({ gained.job, gained.job_xp }, { 2, 0 }, "job level 2")
assert_eq(b:expect("msg").line, "msg 0 Your job level has been increased!")

-- Level 9 on a level-3 monster: 6 levels above, 20 % (12 → 2); job 4 × 20 % → 0.
world.command("player.level", { level = 9, player = "Brawler" })
b:received()
world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
world.command("monster.kill", { radius = 5, player = "Brawler" })
assert_eq(b:expect("lev").line, "lev 9 2 2 0 7500 90 0 4 0 0 10000 0", "the penalty")

-- A relog keeps the levels and the experience.
b:leave()
local again = login("brawler")
assert_eq(find(again.join, "lev").line, "lev 9 2 2 0 7500 90 0 4 0 0 10000 0", "after a relog")
local stored = world.player("Brawler")
assert_eq({ stored.level, stored.level_xp, stored.job_level, stored.job_xp }, { 9, 2, 2, 0 }, "as stored")

-- In game, a name after the amount is the player, not the kind (PR #23 review: `$xp 5 Brawler`).
local k = quick_login("keeper")
k:received()
k:send("$xp 5 Brawler")
local said = k:expect("say")
assert_eq({ said.color, string.sub(said.message, 1, 20) }, { 12, "Brawler got 5 level " }, said.message)
