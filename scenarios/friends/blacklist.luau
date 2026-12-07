-- The blacklist (D162; docs/spec/social/friends.md §5): `blins` adds a character, online or offline (a reference
-- needed it online on the same channel); a blacklist stops friend requests both ways; a friend is not blacklisted;
-- `bldel` takes it off; the list survives an entry.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:received()
bo:received()

ada:send("blins " .. bo.id)
assert_eq(ada:expect("blinit").line, string.format("blinit %d|Bo", bo.id))
assert_eq(ada:expect("info").line, "info Player Bo added to blacklist!")
ada:send("fins 1 " .. bo.id)
assert_eq(ada:expect("info").line, "info This player is on your blacklist.")
bo:send("fins 1 " .. ada.id)
assert_eq(bo:expect("info").line, "info You have been blocked.")
ada:expect_none("dlg")

-- Offline: Cy leaves, Ada blacklists it all the same.
local cy_id = cy.id
cy:leave()
ada:send("blins " .. cy_id)
assert_eq(ada:expect("blinit").line, string.format("blinit %d|Bo %d|Cy", bo.id, cy_id))
ada:received()

-- Off again; the list as saved at the next entry.
ada:send("bldel " .. bo.id)
assert_eq(ada:expect("blinit").line, string.format("blinit %d|Cy", cy_id))
assert_eq(ada:expect("info").line, "info Removed the player from blacklist!")
ada:leave()
ada = login("ada")
assert_eq(ada.lists[2].line, string.format("blinit %d|Cy", cy_id))
