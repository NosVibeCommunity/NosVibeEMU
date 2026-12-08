-- `player.hero_level` (`$hlvl`; docs/spec/rewards/experience.md §8): the hero level 0 to the content's highest (3 in
-- the synthetic tables), its experience 0, full HP and MP, `lev`; no message, no effect (the reference's `hlevel`).
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$hlvl 2")
local lev = k:expect("lev")
assert_eq({ lev.words[9], lev.words[10] }, { "0", "2" }, "hero XP 0, hero level 2")
assert_eq(k:expect("say").color, 12)
k:expect_none("levelup")
a:expect_none("eff")

world.command("player.xp", { amount = 5, kind = "hero", player = "Ada" })
a:received()
local answer = world.command("player.hero_level", { level = 3, player = "Ada" })
assert_eq({ answer.player, answer.hero }, { "Ada", 3 })
local alev = a:expect("lev")
assert_eq({ alev.words[9], alev.words[10] }, { "0", "3" }, "the highest, its experience gone")
assert_eq(world.player("Ada").hero_level, 3)

local ok, why = pcall(world.command, "player.hero_level", { level = 4, player = "Ada" })
assert_eq(ok, false, "above the content's highest")
assert(string.find(tostring(why), "highest", 1, true), tostring(why))

-- Back to none.
assert_eq(world.command("player.hero_level", { level = 0, player = "Ada" }).hero, 0)
assert_eq(a:expect("lev").words[10], "0")
