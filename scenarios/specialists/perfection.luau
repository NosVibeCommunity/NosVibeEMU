-- `sp.perfection` (`$perf`; docs/spec/specialists/cards.md §3): the worn card's perfection count (0 to 100) and its
-- eight values (0 to 50: attack, defence, element, HP/MP, fire, water, light, shadow) set at once, as the reference's
-- `sp perf`; `slinfo` again. Past the content's limits, refused.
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
world.create_item("Spec", 9050)
p:send("wear 0 0")
p:expect("equip")
p:received()

p:send("$perf 12 1 2 3 4 5 6 7 8")
local info = p:expect("slinfo")
assert_eq(p:expect("say").color, 12)
local answer = world.command("sp.perfection", {
    count = 100, attack = 50, defence = 0, element = 0, hp_mp = 0, fire = 0, water = 0, light = 0, shadow = 50,
    player = "Spec",
})
assert_eq({ answer.player, answer.vnum, answer.count }, { "Spec", 9050, 100 })
assert_eq(answer.values, { 50, 0, 0, 0, 0, 0, 0, 50 })
assert(p:expect("slinfo").line ~= info.line, "slinfo shows the new perfection")
assert_eq(world.audit("Spec").clean, true, "the change is logged")

local ok = pcall(world.command, "sp.perfection", {
    count = 101, attack = 0, defence = 0, element = 0, hp_mp = 0, fire = 0, water = 0, light = 0, shadow = 0,
    player = "Spec",
})
assert_eq(ok, false, "at most 100 perfections")
p:send("$perf 1 51 0 0 0 0 0 0 0")
assert_eq(p:expect("say").color, 11, "no value past 50")
