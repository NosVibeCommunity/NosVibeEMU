-- Leaving with a held answer (D141 §5): the final save carries the outcome. Stored, the next login shows it; not
-- stored, the store still holds the state before the attempt: the attempt never happened, and the client never saw
-- it. The audit is clean either way.
local ada = quick_login("ada")
ada:received()
world.command("player.gold", { amount = "10", player = "Ada" })
ada:expect("gold")

-- The attempt's save fails; Ada leaves before the retry: her final save is stored.
world.fail_saves(1)
world.command("economy.attempt", { delta = 5, player = "Ada" })
ada:expect("say")
ada:leave()
local again = login("ada")
assert_eq(world.player("Ada").gold, 15, "the outcome is in the final save: the next login shows it")
assert_eq(world.audit("Ada").clean, true)
again:leave()

-- Again, but the final save fails too: the attempt never happened.
local third = login("ada")
third:received()
world.fail_saves(2)
world.command("economy.attempt", { delta = 7, player = "Ada" })
third:expect("say")
third:expect_none("gold")
third:leave()
login("ada")
assert_eq(world.player("Ada").gold, 15, "nothing of the attempt was stored")
local audit = world.audit("Ada")
assert_eq(audit.clean, true)
assert_eq(audit.gold, 15)
