-- A game master's speed (`player.speed`, `$speed`; D175, docs/spec/stats/api.md §7a): set, it stands for the sheet's
-- speed: `cond` to the player, its walks checked at it, the others see it in `mv`; kept across a map change (the join's
-- `cond`), the reconciler content with it; `$speed` alone (or `off`) gives the sheet's back. 1 to 59; a player may not.
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$speed 40")
assert_eq(k:expect("cond").speed, 40, "cond at the new speed")
assert_eq(k:expect("say").color, 12, "the answer, green")
assert_eq(world.player("Keeper").speed, 40, "the server has it")
k:send("walk 12 6 0 40")
assert_eq(a:expect("mv").speed, 40, "the walk is checked at it, Ada sees it")
k:expect_none("tp", { within_ms = 200 })

-- Over MCP, on another player: the answer has the speed and the sheet's own.
local answer = world.command("player.speed", { speed = "25", player = "Ada" })
assert_eq({ answer.player, answer.speed, answer.own }, { "Ada", 25, 14 })
assert_eq(a:expect("cond").speed, 25)

-- Kept across a map change: the join's `cond` has it; the stats reconciler expects it.
world.teleport("Keeper", 2, 3, 18)
local join = k:expect_join()
assert_eq(find(join, "cond").speed, 40, "the join's cond")
assert_eq(content.check().violations, {}, "the reconciler expects the override")

-- Out of range: refused, red.
k:send("$speed 60")
assert_eq(k:expect("say").color, 11, "60 is past the reference's 59")
local ok, why = pcall(world.command, "player.speed", { speed = "0", player = "Keeper" })
assert_eq(ok, false, "0 is refused")
assert(string.find(tostring(why), "usage", 1, true), tostring(why))

-- Back to the sheet's: `$speed` alone; `$speed Ada`, a name, resets Ada's (PR #23 review: not a speed `Ada`); then
-- `off` over MCP.
k:send("$speed")
assert_eq(k:expect("cond").speed, 14, "the class's base speed again")
assert_eq(k:expect("say").message, "Keeper's speed: 14.")
k:send("$speed Ada")
assert_eq(a:expect("cond").speed, 14, "Ada's own speed again")
assert_eq(k:expect("say").message, "Ada's speed: 14.", "the name was the player")
world.command("player.speed", { speed = "25", player = "Ada" })
assert_eq(a:expect("cond").speed, 25)
assert_eq(world.command("player.speed", { speed = "off", player = "Ada" }).own, nil, "no own speed: not overridden")
assert_eq(a:expect("cond").speed, 14)

-- A player may not: nothing at all.
a:send("$speed 50")
a:expect_none("say")
a:expect_none("cond")
