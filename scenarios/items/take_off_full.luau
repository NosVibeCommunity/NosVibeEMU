-- Taking off into a full pocket is refused (docs/spec/items/equipment.md §3): "Not enough space in inventory!" in the
-- middle of the screen and in the chat; once a slot is freed (`b_i`), the item goes there.
local c = quick_login("crammed")

c:send("remove 0 0")
assert_eq(c:expect_next("msg").line, "msg 0 Not enough space in inventory!", "on the screen")
assert_eq(c:expect_next("say").message, "Not enough space in inventory!", "and in the chat")
c:expect_none("equip")

c:send("b_i 0 17")
c:expect_next("dlg")
c:send("b_i^0^17^1")
c:expect_next("dlg")
c:send("b_i^0^17^2")
assert_eq(c:expect_next("ivn").line, "ivn 0 17.0.0.0.0", "slot 17 is free")

c:send("remove 0 0")
assert_eq(c:expect_next("equip").line, "equip 0 0", "nothing worn")
assert_eq(c:expect_next("ivn").line, "ivn 0 17.1.0.0.0.0", "the sword in the freed slot")
local eq = c:expect_next("eq")
assert_eq(eq.worn, "-1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1", "drawn without it")
