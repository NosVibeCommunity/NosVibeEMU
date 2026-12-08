-- `sp.cooldown` (`$spcd`; docs/spec/specialists/cards.md §3): the transformation's cooldown ends at once, `sd 0`; the
-- card may be used again (the bar starts) without the cooldown's end message.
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
p:send("sl 0")
time.advance(2000)
p:send("sl 1")
p:received()

-- Turned back: the cooldown runs.
p:send("sl 0")
assert_eq(p:expect("sd").line, "sd 10", "the cooldown")
p:received()
p:send("$spcd")
assert_eq(p:expect("sd").line, "sd 0", "ended")
assert_eq(p:expect("say").color, 12)
p:send("sl 0")
assert_eq(p:expect_next("delay").line, "delay 2000 3 #sl^1", "the bar starts again at once")
time.advance(11000)
p:expect_none("sd")

local answer = world.command("sp.cooldown", { player = "Spec" })
assert_eq({ answer.player, answer.was_cooling }, { "Spec", false })
