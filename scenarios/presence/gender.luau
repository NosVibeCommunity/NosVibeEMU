-- `player.gender` (`$sex`; docs/spec/world/visibility.md §5): toggled without a value, set with one. The player gets
-- the message, `eq` and `p_sex`; the others of its map its `in` again; the map `c_mode` and the transformation's
-- effect (196).
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()
local before = world.player("Keeper")

k:send("$sex")
assert_eq(k:expect_next("msg").line, "msg 0 Your gender has been changed.", "the message in the middle")
local eq = k:expect_next("eq")
assert_eq(eq.gender, 1, "female now")
assert_eq(k:expect_next("p_sex").line, "p_sex 1", "the window's gender")
assert_eq(k:expect("c_mode").words[2], tostring(k.id), "its form to the map")
assert_eq(k:expect("eff").effect, 196, "the transformation's effect")
assert_eq(k:expect("say").color, 12)
local seen = a:expect("in")
assert_eq({ seen.name, seen.gender }, { "Keeper", 1 }, "Ada draws it again")
assert_eq(a:expect("c_mode").words[2], tostring(k.id))
assert_eq(a:expect("eff").effect, 196)
k:expect_none("in")

-- With a value, over MCP: the answer names it.
local answer = world.command("player.gender", { gender = "male", player = "Keeper" })
assert_eq({ answer.player, answer.gender }, { "Keeper", "male" })
assert_eq(k:expect("p_sex").line, "p_sex 0")
assert_eq(a:expect("in").gender, 0)
assert_eq(world.player("Keeper").class, before.class, "nothing else changed")

-- A player may not.
a:send("$sex")
a:expect_none("p_sex")
a:expect_none("say")

-- Saved with the character (visibility.md §5): after a relog, Keeper is still the gender last set.
world.command("player.gender", { gender = "female", player = "Keeper" })
k:received()
k:leave()
local again = login("keeper")
assert_eq(find(again.join, "c_info").gender, 1, "female after the relog")
