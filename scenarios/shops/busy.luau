-- While a durable answer is held (its save failed and is sent again), the shops and crafting refuse (D141,
-- docs/spec/economy/durability.md §1): nothing is bought until the answer is released.
local ada = quick_login("ada")
ada:received()
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
world.command("player.gold", { amount = "500", player = "Ada" })
ada:expect("gold")
ada:send("shopping 1 0 2 1")
ada:expect("n_inv")

world.fail_saves(1)
world.command("economy.attempt", { delta = 10, player = "Ada" })
ada:expect("say")
ada:send("buy 2 1 1 1")
assert_eq(ada:expect("s_memo").line, "s_memo 3 Your last action is still being saved. Try again in a moment.")
ada:expect_none("ivn")

time.advance(10000)
assert_eq(ada:expect("gold").line, "gold 510 0", "released")
ada:send("buy 2 1 1 1")
assert_eq(ada:expect("gold").line, "gold 500 0")
assert_eq(world.audit("Ada").clean, true)
