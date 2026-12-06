-- A durable action's answer is held until the save that holds its outcome is stored, then shown (D141,
-- docs/spec/economy/durability.md); every gold change goes through the one gold path and is logged (D140), so the
-- audit is clean (D142). `economy.attempt` is the development-only durable action until the upgrades have theirs.
local ada = quick_login("ada")
ada:received()

-- `player.gold` through the gold path: set, add, take; refused past the limit and below 0.
assert_eq(world.command("player.gold", { amount = "100", player = "Ada" }).gold, 100)
assert_eq(ada:expect("gold").line, "gold 100 0")
assert_eq(world.command("player.gold", { amount = "+50", player = "Ada" }).gold, 150)
assert_eq(world.command("player.gold", { amount = "-20", player = "Ada" }).gold, 130)
local ok, why = pcall(world.command, "player.gold", { amount = "-131", player = "Ada" })
assert_eq(ok, false, "below 0 is refused")
assert(string.find(tostring(why), "not enough gold", 1, true), tostring(why))
ok, why = pcall(world.command, "player.gold", { amount = "1000000001", player = "Ada" })
assert_eq(ok, false, "past the limit is refused")
assert(string.find(tostring(why), "pass the limit", 1, true), tostring(why))
ada:received()

-- The attempt: its answer comes once its save is stored (at once here: the store is up).
local answer = world.command("economy.attempt", { delta = -30, player = "Ada" })
assert_eq(answer.gold, 100, "the gold after the attempt")
assert_eq(ada:expect("gold").line, "gold 100 0", "the held answer, released")
assert_eq(ada:expect_next("say").message, "The attempt is done.")
assert_eq(world.player("Ada").gold, 100)

-- Forced outcomes queue for the next attempts (D143), development only; `clear` forgets them.
local forced = world.command("upgrade.force", { outcome = "destroy", count = 2, player = "Ada" })
assert_eq(forced.forced[1][1], "destroy")
assert_eq(forced.forced[1][2], 2)
forced = world.command("upgrade.force", { outcome = "17", player = "Ada" })
assert_eq(#forced.forced, 2, "a value after the destroys")
assert_eq(#world.command("upgrade.force", { outcome = "clear", player = "Ada" }).forced, 0)

-- Every change is in the store's gold log: the balances chain to the stored gold.
local audit = world.audit("Ada")
assert_eq(audit.clean, true, "the audit is clean")
assert_eq(audit.gold, 100)
assert_eq(audit.gold_events, 4, "set, add, take and the attempt")
