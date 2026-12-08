-- `player.hair_color` (`$haircolor`) and `player.hair_style` (`$hairstyle`; docs/spec/world/visibility.md §5): the
-- new look in `eq` to the map. The colour 0 to 127 (the reference's palette); the style one of the reference's (0 to
-- 4, 10 to 15), an adventurer's 0 or 1.
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$haircolor 12")
assert_eq(k:expect("eq").hair_color, 12, "its own eq")
assert_eq(a:expect("eq").hair_color, 12, "the map's")
assert_eq(k:expect("say").color, 12)

local answer = world.command("player.hair_color", { color = 127, player = "Ada" })
assert_eq({ answer.player, answer.color }, { "Ada", 127 })
assert_eq(k:expect("eq").hair_color, 127, "the map sees Ada's")
a:received()
local ok, why = pcall(world.command, "player.hair_color", { color = 128, player = "Ada" })
assert_eq(ok, false, "past the palette")
assert(string.find(tostring(why), "usage", 1, true), tostring(why))

-- An adventurer wears style 0 or 1 only.
assert_eq(world.command("player.hair_style", { style = 1, player = "Keeper" }).style, 1)
assert_eq(a:expect("eq").hair_style, 1)
ok, why = pcall(world.command, "player.hair_style", { style = 13, player = "Keeper" })
assert_eq(ok, false, "not for an adventurer")
assert(string.find(tostring(why), "adventurer", 1, true), tostring(why))
ok, why = pcall(world.command, "player.hair_style", { style = 7, player = "Keeper" })
assert_eq(ok, false, "7 is no style")

-- Another class wears the others.
world.command("player.class", { class = "mage", player = "Keeper" })
k:received()
a:received()
k:send("$hairstyle 13")
assert_eq(a:expect("eq").hair_style, 13)
assert_eq(world.player("Keeper").class, 3, "a mage")

-- Saved with the character (visibility.md §5): after a relog, Keeper keeps the colour and style, and Ada hers.
k:received()
k:leave()
local again = login("keeper")
local info = find(again.join, "c_info")
assert_eq({ info.hair_style, info.hair_color }, { 13, 12 }, "the style and colour after the relog")
a:leave()
assert_eq(find(login("ada").join, "c_info").hair_color, 127, "Ada's colour after hers")
