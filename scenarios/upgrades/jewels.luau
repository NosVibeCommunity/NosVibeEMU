-- The glove and boot sum, partner conversion and cellons (D146, D147; docs/spec/upgrades/equipment.md and
-- jewels.md), outcomes forced, the audit clean after each.
local s = quick_login("smith")
s:received()
world.teleport("Smith", nil, 18, 3)
s:expect("tp")
world.command("player.gold", { amount = "100000", player = "Smith" })
world.create_item("Smith", 62) -- gloves, equipment slot 0
world.create_item("Smith", 62) -- slot 1
world.create_item("Smith", 1203, 99)
s:received()

-- The sum: the left gloves gain the right's upgrade + 1 and resistances; pdti names the left slot.
s:send("n_run 12 8 2 1")
assert_eq(s:expect("wopen").line, "wopen 8 0")
world.command("upgrade.force", { outcome = "success", player = "Smith" })
s:send("up_gr 8 0 0 0 1")
assert_eq(s:expect("pdti").line, "pdti 10 62 1 0 1 0")
assert_eq(s:expect("msg").line, "msg 0 Combination successful!")
-- Not two of a kind: refused and answered.
world.create_item("Smith", 1)
s:received()
s:send("up_gr 8 0 0 0 1")
assert_eq(s:expect("say").message, "These items can't be combined.")
assert_eq(world.audit("Smith").clean, true, "audit after the sum")

-- Partner conversion of an archer's bow (slot 2 after the sword at 1): a new item of the partner weapon.
world.create_item("Smith", 67)
s:received()
s:send("n_run 12 0 2 1")
assert_eq(s:expect("wopen").line, "wopen 0 0")
s:send("up_gr 0 0 2")
assert_eq(s:expect("msg").line, "msg 0 The item has been changed into partner equipment.")
assert_eq(world.audit("Smith").clean, true, "audit after the conversion")

-- Cellons: a ring (slot 3) and two level-1 cellons (main pocket); a success adds a drawn line, a failure spends the
-- cellon anyway; the eraser clears the lines.
world.create_item("Smith", 30)
world.create_item("Smith", 1226, 2)
world.create_item("Smith", 1228)
s:received()
s:send("n_run 10 0 2 1")
assert_eq(s:expect("wopen").line, "wopen 3 0")
world.command("upgrade.force", { outcome = "success", player = "Smith" })
world.command("upgrade.force", { outcome = "0", player = "Smith" })
world.command("upgrade.force", { outcome = "0", player = "Smith" })
s:send("up_gr 3 0 0 3 0 1 0")
assert_eq(s:expect("msg").line, "msg 0 Option added.")
world.command("upgrade.force", { outcome = "fail", player = "Smith" })
s:send("up_gr 3 0 0 3 0 1 0")
assert_eq(s:expect("msg").line, "msg 0 The Cellon has disappeared because you failed to add options.")
s:send("u_i 1 0 1 1 0 0 0 0 3")
assert_eq(s:expect("msg").line, "msg 0 The cellon option has been erased.")
assert_eq(world.audit("Smith").clean, true, "audit after the cellons")

-- One unforced cellon: the shard's seeded generator decides the outcome, the option and its value.
world.create_item("Smith", 1226)
s:received()
s:send("up_gr 3 0 0 3 0 1 0")
s:expect("msg")
assert_eq(world.audit("Smith").clean, true, "audit after an unforced cellon")
