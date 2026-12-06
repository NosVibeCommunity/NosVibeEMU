-- Transforming with a specialist card (docs/spec/specialists/transformation.md): the bar (`sl 0`: `delay` to the
-- player, `guri 2` to the map), `sl 1` once it is over (`sp`, then `c_mode` to the map, the end of the dancing and the
-- effect), the look a player arriving later sees in `in`, turning back (`c_mode` 0, the cooldown's chat line and
-- `sd 10`), the cooldown refusing the bar with its seconds, and its end (`sd 0`). The card is a test item added here
-- (item morph 2: the look and the card's skills' `upgrade_type`), worn by command.
local card = [==[
[[item]]
id = 9001
name = 8
pocket = "equipment"
kind = "specialist"
slot = "specialist"
classes = ["adventurer"]
morph = 2
specialist = { morph = 1, points = 5, speed = 2 }
]==]
assert_eq(content.edit({ ["items/09.toml"] = card }).result, "applied", "the test card added")

local s = quick_login("smith")
local a = quick_login("ada")
s:received()
world.create_item("Smith", 9001)
s:received()
s:send("wear 0 0")
assert_eq(s:expect("equip").line, "equip 0 0 12.9001.0.0.0.0", "the card worn")
s:received()
a:received()

-- The bar: `delay` to the player, the dancing to the map.
s:send("sl 0")
assert_eq(s:expect_next("delay").line, "delay 2000 3 #sl^1", "the bar")
assert_eq(a:expect_next("guri").line, "guri 2 1 " .. s:expect_next("guri").words[3] .. " 0", "the map sees it")

-- Too early, `sl 1` does nothing; once the bar is over it transforms.
s:send("sl 1")
s:expect_none("c_mode")
time.advance(2000)
s:received()
a:received()
s:send("sl 1")
assert_eq(s:expect_next("sp").line, "sp 0 5000 1000 1000", "the pool: a new character's, the content's maximum")
local mode = s:expect_next("c_mode")
assert_eq({ mode.words[3], mode.words[4], mode.words[5] }, { "2", "0", "0" }, "the card's morph, upgrade and wings")
-- The sheet, the card's skills and `lev` come between (task 6.3), then the end of the dancing and the effect.
s:expect("guri")
assert_eq(s:expect_next("eff").words[3], "196", "the transform effect")
assert_eq(a:expect_next("c_mode").line, mode.line, "the map sees the form")

-- A player arriving later sees the form in `in`.
local b = quick_login("bo")
local seen = nil
for _, packet in b.join do
    if packet.header == "in" and packet.name == "Smith" then
        seen = packet
    end
end
assert_eq(seen and seen.morph, 2, "Smith's form in its in")
s:received()
a:received()

-- Turning back: `c_mode` with no form, the cooldown's chat line and `sd 10`.
s:send("sl 0")
assert_eq(s:expect_next("c_mode").words[3], "0", "no form")
s:expect("guri")
assert_eq(s:expect_next("say").message, "Specialist transformation in cooldown: 10 sec.", "the cooldown")
assert_eq(s:expect_next("sd").line, "sd 10", "its seconds")

-- The cooldown refuses the bar, with its seconds; its end is told.
time.advance(3500)
s:received()
s:send("sl 0")
assert_eq(s:expect_next("msg").line, "msg 0 Specialist Card is in cooldown - 6 second(s).", "refused")
time.advance(6600)
assert_eq(s:expect("say").message, "Specialist transformation cooldown finished.", "over")
assert_eq(s:expect_next("sd").line, "sd 0", "sd 0")

-- Without a card, `sl` is refused with its message.
a:received()
a:send("sl 0")
assert_eq(a:expect_next("msg").line, "msg 0 You are not wearing a Specialist Card!", "no card")
