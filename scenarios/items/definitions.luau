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

-- The worn weapon's damage changes: the stats system's reconciler rebuilds the sheet and sends the character window
-- (`sc`: 50-90 plus the base 10, hit 3 plus 10); the inventory sends nothing, the next information window shows it.
local changed = added:gsub("damage = %[5, 9%]", "damage = [50, 90]")
assert_eq(content.edit({ ["items/02.toml"] = changed }).result, "applied", "the weapon changed")
-- The rebuild cuts the stored MP 221 to the maximum 60, first shown here (PR #12, P1).
assert_eq(r:expect_next("stat").line, "stat 221 221 60 60 0 66816", "the MP cut to its maximum")
assert_eq(r:expect_next("sc").line, "sc 0 0 60 100 13 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0", "the window follows")
r:expect_none("e_info")
r:send("eqinfo 0 0")
assert_eq(r:expect_next("e_info").line, "e_info 0 2002 0 0 0 0 50 90 3 0 0 0 0 10 -1 0 0 0 0 0 0 0 0", "the new damage")

-- Both definitions removed, while worn and in the pocket.
assert_eq(content.edit({ ["items/02.toml"] = false }).result, "applied", "the items removed")
-- The inert weapon adds nothing: the window shows the bare base again.
assert_eq(r:expect_next("sc").line, "sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0", "inert")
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
