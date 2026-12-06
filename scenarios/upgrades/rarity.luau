-- Rarity gambling (D146, docs/spec/upgrades/rarity.md) at the rarity window (n_run 12 7): the question before an
-- unprotected gamble, a success drawing the new rarity (never 8 on a normal item), the scroll's kept item, a failure
-- destroying it; one unforced gamble; the audit clean after each.
local s = quick_login("smith")
s:received()
world.teleport("Smith", nil, 18, 3)
s:expect("tp")
world.command("player.gold", { amount = "100000", player = "Smith" })
world.create_item("Smith", 1) -- slot 0
world.create_item("Smith", 1) -- slot 1
world.create_item("Smith", 1200, 99)
world.create_item("Smith", 1204, 2)
s:received()
s:send("n_run 12 7 2 1")
assert_eq(s:expect("wopen").line, "wopen 7 0")

-- Unprotected: the question first, nothing spent.
s:send("up_gr 7 0 0")
assert_eq(string.find(s:expect("qna").line, "qna #up_gr^7^0^0^1 ", 1, true), 1)
s:expect_none("gold")

-- The answer: success, the draw's last number is rarity 7 (the highest of a normal item).
world.command("upgrade.force", { outcome = "success", player = "Smith" })
world.command("upgrade.force", { outcome = "999999", player = "Smith" })
s:send("up_gr 7 0 0 1")
assert_eq(s:expect("gold").line, "gold 99500 0")
assert_eq(s:expect("msg").line, "msg 0 Gambling succeeded! New rarity level: 7")
assert_eq(world.audit("Smith").clean, true, "audit after a success")

-- The scroll: a lower draw keeps the rarity; a failure keeps the item.
world.command("upgrade.force", { outcome = "success", player = "Smith" })
world.command("upgrade.force", { outcome = "0", player = "Smith" })
s:send("up_gr 21 0 0")
assert_eq(s:expect("msg").line, "msg 0 Gambling failed, but the item was saved from destruction.")

-- Unprotected failure: the second sword is destroyed.
world.command("upgrade.force", { outcome = "fail", player = "Smith" })
s:send("up_gr 7 0 1 1")
assert_eq(s:expect("msg").line, "msg 0 Gambling failed! The item was destroyed.")
assert_eq(world.audit("Smith").clean, true, "audit after a destroyed item")

-- One unforced gamble with the last scroll: the shard's seeded generator decides.
s:received()
s:send("up_gr 21 0 0")
s:expect("msg")
assert_eq(world.audit("Smith").clean, true, "audit after an unforced gamble")
