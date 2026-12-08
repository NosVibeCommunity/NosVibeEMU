-- `sp.level` (`$splvl`; docs/spec/specialists/cards.md §3): the worn card's level (1 to 99), its experience 0, the
-- job level-up effect (8) to the map, `slinfo` again; while transformed with it, `lev` shows the card's level. Refused
-- without a card. Card 9050 is a test card (the synthetic card 50's look).
local card = [==[
[[item]]
id = 9050
name = 8
pocket = "equipment"
kind = "specialist"
slot = "specialist"
classes = ["swordsman"]
morph = 1
specialist = { morph = 0, points = 5, speed = 2 }
]==]
assert_eq(content.edit({ ["items/09.toml"] = card }).result, "applied", "the test card added")
local p = quick_login("specialist")
local k = quick_login("keeper")
world.create_item("Spec", 9050)
p:send("wear 0 0")
p:expect("equip")
p:received()

p:send("$splvl 5")
assert_eq(p:expect("eff").effect, 8, "the job level-up effect")
p:expect("slinfo")
assert_eq(p:expect("say").color, 12)
local answer = world.command("sp.set", { what = "xp", value = 40, player = "Spec" })
assert_eq({ answer.player, answer.level, answer.xp }, { "Spec", 5, 40 })

-- Transformed: `lev`'s job fields show the card; a new level sets its experience to 0.
p:send("sl 0")
time.advance(2000)
p:received()
p:send("sl 1")
p:received()
answer = world.command("sp.level", { level = 7, player = "Spec" })
assert_eq({ answer.player, answer.vnum, answer.level }, { "Spec", 9050, 7 })
local lev = p:expect("lev")
assert_eq({ lev.words[3], lev.words[4] }, { "7", "0" }, "the card's level, its experience 0")

local ok, why = pcall(world.command, "sp.level", { level = 100, player = "Spec" })
assert_eq(ok, false, "past 99")
ok, why = pcall(world.command, "sp.level", { level = 5, player = "Keeper" })
assert_eq(ok, false, "no card worn")
assert(string.find(tostring(why), "no specialist card", 1, true), tostring(why))
