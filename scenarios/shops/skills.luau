-- The skill shop (D135; docs/spec/shops/shops.md §4): the field's NPC 2 (client ID 4, on (16, 1)) teaches 1800 (100
-- gold, 4 class points, job level 2), the passive 1801 (level 2) and two upgrades of 1800 of one kind (1802, 1803).
local ada = quick_login("ada", { map = 2, x = 16, y = 3 })
ada:received()
world.command("player.gold", { amount = "1000", player = "Ada" })
ada:expect("gold")

ada:send("shopping 0 0 2 4")
assert_eq(ada:expect("n_inv").line, "n_inv 2 4 0 0 200 1800 1801 1802 1803 1804")
ada:send("buy 2 4 200 0")
assert_eq(ada:expect("say").message, "You have already learnt this skill.")
ada:send("buy 2 4 1800 0")
assert_eq(ada:expect("msg").line, "msg 0 Not enough CP.")

world.command("player.level", { level = 1, job = 4, player = "Ada" })
ada:received()
ada:send("buy 2 4 1802 0")
assert_eq(ada:expect("say").message, "You need to learn the basic skill first.")
ada:send("buy 2 4 1800 0")
assert_eq(ada:expect("msg").line, "msg 0 You learned a new skill!")
assert_eq(ada:expect("gold").line, "gold 900 0")
ada:expect("ski")
ada:send("buy 2 4 1802 0")
ada:expect("ski")
-- Another upgrade of the same kind asks first; its Yes replaces the first.
ada:send("buy 2 4 1803 0")
assert_eq(ada:expect("qna").line, "qna #buy^2^4^1803^1 Do you want to replace the current skill upgrade of that type?")
ada:send("buy 2 4 1803 1")
assert_eq(ada:expect("ski").line, "ski 0 200 201 1803 1800")
ada:send("buy 2 4 1801 0")
assert_eq(ada:expect("msg").line, "msg 0 Your level is too low!")

-- Selling a skill forgets it and its upgrades, no refund; a basic skill is not taken back.
ada:send("sell 2 4 200")
assert_eq(ada:expect("say").message, "You can't refund this skill!")
ada:send("sell 2 4 1800")
assert_eq(ada:expect("ski").line, "ski 0 200 201")
ada:expect_none("gold")
assert_eq(world.audit("Ada").clean, true)
