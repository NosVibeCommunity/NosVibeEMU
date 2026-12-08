-- `effect.play` (`$eff`; docs/spec/world/visibility.md §6): `eff 1 <id> <effect>` to the player's map; to the game
-- master alone while it is invisible.
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$eff 3005")
local eff = a:expect("eff")
assert_eq({ eff.kind, eff.id, eff.effect }, { 1, k.id, 3005 }, "Ada sees it")
assert_eq(k:expect("eff").effect, 3005, "so does the game master")
assert_eq(k:expect("say").color, 12)

local answer = world.command("effect.play", { effect = 196, player = "Ada" })
assert_eq({ answer.player, answer.effect }, { "Ada", 196 })
assert_eq(k:expect("eff").id, a.id)

-- Invisible, the game master alone sees its own.
world.invisible("Keeper", true)
a:received()
k:received()
k:send("$eff 8")
assert_eq(k:expect("eff").effect, 8)
a:expect_none("eff")

local ok = pcall(world.command, "effect.play", { effect = 40000, player = "Keeper" })
assert_eq(ok, false, "past the reference's 16-bit number")
