-- A durable action whose save fails (D141): the player is told once that saving is delayed, is busy for the economy's
-- actions and plays on, what it is sent meanwhile queued behind the answer (PR #19 B4); the save is sent again every
-- 10 s until it is stored, and only then is the answer shown, then what waited behind it.
local ada = quick_login("ada")
ada:received()
world.command("player.gold", { amount = "40", player = "Ada" })
ada:expect("gold")

-- The database is down for one save: the attempt's.
world.fail_saves(1)
world.command("economy.attempt", { delta = 25, player = "Ada" })
assert_eq(ada:expect("say").message, "Saving is delayed; the result shows once it is stored.", "told once")
ada:expect_none("gold")

-- Busy: a second durable action is refused, changing nothing; the player plays on.
local ok, why = pcall(world.command, "economy.attempt", { delta = 1, player = "Ada" })
assert_eq(ok, false, "busy while the answer is held")
assert(string.find(tostring(why), "busy", 1, true), tostring(why))
ada:send("walk 13 6 0 14")
ada:expect_none("cond")

-- Still down at the first retry: nothing shown, not told again.
world.fail_saves(1)
time.advance(10000)
ada:expect_none("gold")
ada:expect_none("say")

-- Up again: the next retry is stored and the answer shows.
time.advance(10000)
assert_eq(ada:expect("gold").line, "gold 65 0", "released once stored")
assert_eq(ada:expect_next("say").message, "The attempt is done.")
ada:expect("cond")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Ada").gold, 65)

-- Not busy any more.
assert_eq(world.command("economy.attempt", { delta = 1, player = "Ada" }).gold, 66)
ada:expect("gold")
