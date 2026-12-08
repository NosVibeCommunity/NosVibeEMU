-- `player.job_level` (`$jlvl`; docs/spec/rewards/experience.md §8): the job level 1 to the content's highest (an
-- adventurer's own: 5 in the synthetic tables, 10 for the others), its experience 0, `lev`, the job level-up effect
-- (8) to the map. The learned skills stay (the reference's reset is not copied).
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$jlvl 5")
local lev = k:expect("lev")
assert_eq({ lev.words[3], lev.words[4] }, { "5", "0" }, "job level 5, its experience 0")
local eff = a:expect("eff")
assert_eq({ eff.id, eff.effect }, { k.id, 8 }, "the map sees the job level-up effect")
assert_eq(k:expect("say").color, 12)
k:expect_none("ski")

-- An adventurer's highest is its own.
k:send("$jlvl 6")
assert_eq(k:expect("say").color, 11, "past an adventurer's highest")
local ok, why = pcall(world.command, "player.job_level", { level = 0, player = "Keeper" })
assert_eq(ok, false, "0 is refused")
assert(string.find(tostring(why), "outside", 1, true), tostring(why))

-- Another class reaches the content's highest.
world.command("player.class", { class = "archer", player = "Keeper" })
k:received()
local answer = world.command("player.job_level", { level = 10, player = "Keeper" })
assert_eq({ answer.player, answer.job }, { "Keeper", 10 })
assert_eq(k:expect("lev").words[3], "10")
assert_eq(world.player("Keeper").job_level, 10)
