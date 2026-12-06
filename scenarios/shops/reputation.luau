-- Items priced in reputation (D136, owner question 4): no tax, reputation spent (`fd`, a red line), the rarity rolled
-- from the shard's generator and the item bound. Tab 2 of the town's NPC 1: a stack at 100 (slot 3), a weapon at 50
-- (slot 4).
local ada = quick_login("ada")
ada:received()
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
-- The dignity first: a new character's is the store's default (the simulator's fixture 0, the database 100).
world.command("player.dignity", { value = -400, player = "Ada" })
ada:expect("fd")
world.command("player.reputation", { value = 120, player = "Ada" })
assert_eq(ada:expect("fd").line, "fd 120 0 -400 4")

ada:send("shopping 2 0 2 1")
assert_eq(ada:expect("n_inv").line, "n_inv 2 1 0 120 1.3.1243.-1.100 0.4.75.0.0.50.0.0", "no tax on reputation")
ada:send("buy 2 1 4 1")
assert_eq(ada:expect("fd").line, "fd 70 0 -400 4")
assert_eq(ada:expect("say").message, "Reputation decreased: -50!")
assert_eq(ada:expect("s_memo").line, "s_memo 1 You bought 1x Practice Sword.")
ada:expect_none("gold")
local weapon = ada:items().items[1]
assert(weapon.rarity >= 1 and weapon.rarity <= 7, "a rolled rarity")
assert_eq(weapon.bound, ada.id, "bound to the buyer")

ada:send("buy 2 1 3 1")
assert_eq(ada:expect("s_memo").line, "s_memo 3 Not enough reputation!")
