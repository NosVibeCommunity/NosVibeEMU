-- An NPC's item shop (D135, D136; docs/spec/shops/shops.md): the tab listed with the dignity tax, equipment charged
-- once, stacks to their size, sales only at the open shop within reach, the gold limit; every change through the gold
-- path and the item log, so the audit is clean. The town's NPC 1 (client ID 1, on (20, 2)) sells on tab 1 a weapon
-- (slot 0, 55), a material (slot 1, 10) and an armour at its row's 120 (slot 2).
local ada = quick_login("ada")
ada:received()
world.command("player.gold", { amount = "1000", player = "Ada" })
ada:expect("gold")

-- Out of reach: nothing is listed.
ada:send("shopping 1 0 2 1")
ada:expect_none("n_inv")
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
ada:send("shopping 1 0 2 1")
assert_eq(ada:expect("n_inv").line, "n_inv 2 1 0 100 0.0.1.1.2.55.0.0 2.1.1200.-1.10 0.2.12.0.0.120.0.0")

-- Equipment: one item, charged once, whatever the amount sent.
ada:send("buy 2 1 0 5")
assert_eq(ada:expect("s_memo").line, "s_memo 1 You bought 1x Practice Sword.")
assert_eq(ada:expect("gold").line, "gold 945 0")
assert_eq(ada:expect("ivn").line, "ivn 0 0.1.1.2.0.0")

-- A stack: up to its stack size, onto the same slot.
ada:send("buy 2 1 1 3")
assert_eq(ada:expect("gold").line, "gold 915 0")
assert_eq(ada:expect("ivn").line, "ivn 2 0.1200.3.0")
ada:send("buy 2 1 1 2")
assert_eq(ada:expect("ivn").line, "ivn 2 0.1200.5.0")

-- The dignity tax: shown and charged alike (110 % at -200: 10 → 11 each).
world.command("player.dignity", { value = -200, player = "Ada" })
assert_eq(ada:expect("fd").line, "fd 0 0 -200 3")
ada:send("shopping 1 0 2 1")
assert_eq(ada:expect("n_inv").line, "n_inv 2 1 0 110 0.0.1.1.2.60.0.0 2.1.1200.-1.11 0.2.12.0.0.132.0.0")
ada:send("buy 2 1 1 1")
assert_eq(ada:expect("gold").line, "gold 884 0")

-- Selling: a twentieth of the price, at least 1 each; the slot empties when all of it is sold.
ada:send("sell 2 1 2 0 6")
assert_eq(ada:expect("s_memo").line, "s_memo 1 Transaction successful")
assert_eq(ada:expect("gold").line, "gold 890 0")
assert_eq(ada:expect("ivn").line, "ivn 2 0.0.0.0.0")
ada:send("sell 2 1 0 0 1")
assert_eq(ada:expect("gold").line, "gold 892 0", "55 / 20")

-- Past the gold limit: refused, nothing sold.
world.create_item("Ada", 1244)
ada:expect("ivn")
world.command("player.gold", { amount = "999999999", player = "Ada" })
ada:expect("gold")
ada:send("sell 2 1 2 0 1")
assert_eq(ada:expect("s_memo").line, "s_memo 3 Maximum amount of gold reached!")
ada:expect_none("ivn")

-- Away from the NPC the shop is closed for the server: nothing is bought or sold.
world.command("player.gold", { amount = "1000", player = "Ada" })
ada:expect("gold")
world.teleport("Ada", nil, 12, 6)
ada:expect("tp")
ada:send("buy 2 1 1 1")
ada:send("sell 2 1 2 0 1")
ada:expect_none("gold")

local audit = world.audit("Ada")
assert_eq(audit.clean, true, "the audit is clean")
