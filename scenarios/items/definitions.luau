-- Item definitions changed and removed under items in use (docs/spec/items/inventory.md §4, D67). The inventory
-- reads every definition at use: a changed definition shows in the next information window; a removed one leaves
-- its items inert, still listed, drawn, moved and taken off, but not worn again and without an information window.
local added = [==[
[[item]]
id = 2001
name = 6
pocket = "equipment"
kind = "jewelry"
slot = "bracelet"

[[item]]
id = 2002
name = 1
price = 10
pocket = "equipment"
kind = "weapon"
slot = "main_weapon"
classes = ["adventurer"]
damage = [5, 9]
hit_rate = 3
]==]
assert_eq(content.edit({ ["items/02.toml"] = added }).result, "applied", "two items added")

local r = quick_login("relic")
r:send("eqinfo 0 0")
assert_eq(r:expect_next("e_info").line, "e_info 0 2002 0 0 0 0 5 9 3 0 0 0 0 10 -1 0 0 0 0 0 0 0 0", "as defined")

-- The worn weapon's damage changes: nothing is sent, the next window shows it.
local changed = added:gsub("damage = %[5, 9%]", "damage = [50, 90]")
assert_eq(content.edit({ ["items/02.toml"] = changed }).result, "applied", "the weapon changed")
r:expect_none("e_info")
r:send("eqinfo 0 0")
assert_eq(r:expect_next("e_info").line, "e_info 0 2002 0 0 0 0 50 90 3 0 0 0 0 10 -1 0 0 0 0 0 0 0 0", "the new damage")

-- Both definitions removed, while worn and in the pocket.
assert_eq(content.edit({ ["items/02.toml"] = false }).result, "applied", "the items removed")
r:send("eqinfo 0 0")
r:expect_none("e_info")
r:send("wear 0 0")
assert_eq(r:expect_next("say").message, "You can't wear this item.", "an inert item is not worn")
r:send("mvi 0 0 1 4")
assert_eq({ r:expect_next("ivn").line, r:expect_next("ivn").line }, { "ivn 0 0.0.0.0.0", "ivn 0 4.2001.0.0.0.0" }, "moved")
r:send("remove 8 0")
assert_eq(r:expect_next("equip").line, "equip 0 0 0.2002.0.0.0.0", "the bracelet taken off")
assert_eq(r:expect_next("ivn").line, "ivn 0 0.2001.0.0.0.0", "into the equipment pocket")
assert_eq(r:expect_next("eq").worn, "-1.-1.2002.-1.-1.-1.-1.-1.-1.-1.-1", "the weapon still drawn")

-- Relogged, the inert items are still there (the golden transcript holds the `inv` lines).
r:leave()
local again = login("relic")
assert_eq(find(again.join, "equip").line, "equip 0 0 0.2002.0.0.0.0", "still worn")
