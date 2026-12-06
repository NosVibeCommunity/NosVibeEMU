-- The equipment upgrade (D146, docs/spec/upgrades/equipment.md): at the upgrade NPC's window (n_run 2), each outcome
-- forced (upgrade.force, D143), the answer held until the save that holds it is stored (D141), the audit clean after
-- each (D142). Synthetic tables: upgrades/equipment.toml.
local s = quick_login("smith")
s:received()
world.teleport("Smith", nil, 18, 3)
s:expect("tp")
world.command("player.gold", { amount = "100000", player = "Smith" })
-- A sword (equipment slot 0), a second one (slot 1), the materials, two protection scrolls and two gold scrolls.
world.create_item("Smith", 1)
world.create_item("Smith", 1)
world.create_item("Smith", 1200, 99)
world.create_item("Smith", 1201, 20)
world.create_item("Smith", 1202, 20)
world.create_item("Smith", 1204, 2)
world.create_item("Smith", 1205, 2)
s:received()

-- No window open: nothing but the end of the working animation.
s:send("up_gr 1 0 0")
assert_eq(string.find(s:expect("guri").line, "guri 6 1 ", 1, true), 1, "the end of the working animation")
s:expect_none("shop_end")

s:send("n_run 2 0 2 1")
assert_eq(s:expect("wopen").line, "wopen 1 0")

-- Success: +1, the row of +0 spent (500 gold, 2 of 1200, 1 of 1201), the green pair and effect 3005.
world.command("upgrade.force", { outcome = "success", player = "Smith" })
s:send("up_gr 1 0 0")
assert_eq(s:expect("gold").line, "gold 99500 0")
s:expect("ivn")
s:expect("eff")
assert_eq(s:expect("msg").line, "msg 0 Upgrade successful!")
assert_eq(s:expect("shop_end").line, "shop_end 1")
assert_eq(world.audit("Smith").clean, true, "audit after a success")

-- Fixed at +1's row (forced): the item keeps +1, marked fixed; then refused without the reinforcement amulet.
world.command("upgrade.force", { outcome = "fixed", player = "Smith" })
s:send("up_gr 1 0 0")
assert_eq(s:expect("msg").line, "msg 0 Level fixed.")
s:send("up_gr 1 0 0")
assert_eq(s:expect("say").message, "You can't gamble with fixed level items.")
assert_eq(s:expect("shop_end").line, "shop_end 1")

-- The second sword: a failure with the protection scroll keeps it; without, destroys it.
world.command("upgrade.force", { outcome = "fail", player = "Smith" })
s:send("up_gr 20 0 1")
assert_eq(s:expect("shop_end").line, "shop_end 0", "a scroll is left")
assert_eq(s:expect("msg").line, "msg 0 Upgrade failed but the item was saved.")
world.command("upgrade.force", { outcome = "fail", player = "Smith" })
s:send("up_gr 1 0 1")
s:expect("ivn")
assert_eq(s:expect("msg").line, "msg 0 Upgrade failed!")
assert_eq(world.audit("Smith").clean, true, "audit after a destroyed item")

-- The gold scroll: half the gold of the row.
world.create_item("Smith", 1)
s:received()
world.command("upgrade.force", { outcome = "success", player = "Smith" })
s:send("up_gr 43 0 1")
assert_eq(s:expect("shop_end").line, "shop_end 0")
s:expect("msg")
s:received()

-- Saving fails: the answer waits (the player is told once), a second attempt is busy, then the retry stores it.
world.fail_saves(1)
world.command("upgrade.force", { outcome = "success", count = 2, player = "Smith" })
s:send("up_gr 1 0 1")
assert_eq(s:expect("say").message, "Saving is delayed; the result shows once it is stored.")
s:expect_none("shop_end")
s:send("up_gr 1 0 1")
assert_eq(s:expect("say").message, "Your last action is still being saved. Try again in a moment.")
time.advance(10000)
assert_eq(s:expect("msg").line, "msg 0 Upgrade successful!")
assert_eq(world.audit("Smith").clean, true, "audit after the delayed save")

-- One unforced attempt: the shard's seeded generator decides (the same in both runs of the simulator).
world.create_item("Smith", 1)
s:received()
s:send("up_gr 1 0 2")
s:expect("msg")
assert_eq(world.audit("Smith").clean, true, "audit after an unforced attempt")
