-- Friend requests (D162; docs/spec/social/friends.md §3, §4): `fins 1` asks the other (`dlg` with `#fins^2` and
-- `#fins^0`); `fins 2` makes the friendship (both rows at once, both told, both lists sent again); `fins 0` tells the
-- inviter; an answer without an invitation does nothing; `fdel` deletes both rows; already friends is told.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:received()
bo:received()

ada:send("fins 1 " .. bo.id)
local dlg = bo:expect("dlg")
assert_eq(
    dlg.line,
    string.format("dlg #fins^2^%d #fins^0^%d Do you want to become friends with Ada?", ada.id, ada.id)
)
bo:send(string.format("#fins^2^%d", ada.id))
assert_eq(ada:expect("info").line, "info Friend request accepted!")
assert_eq(ada:expect("finit").line, string.format("finit %d|0|1|Bo", bo.id))
assert_eq(bo:expect("info").line, "info Friend request accepted!")
assert_eq(bo:expect("finit").line, string.format("finit %d|0|1|Ada", ada.id))

ada:send("fins 1 " .. bo.id)
assert_eq(ada:expect("info").line, "info Player Bo is already your friend!")

-- Refused; an answer without an invitation.
ada:send("fins 1 " .. cy.id)
cy:expect("dlg")
cy:send("fins 0 " .. ada.id)
assert_eq(ada:expect("info").line, "info Friend request refused.")
cy:send("fins 2 " .. ada.id)
ada:expect_none("info")
cy:expect_none("finit")

-- Friend requests blocked.
cy:send("gop 2 0")
cy:received()
ada:send("fins 1 " .. cy.id)
assert_eq(ada:expect("info").line, "info The player is blocking friend requests.")
cy:expect_none("dlg")

-- Deleted, both rows.
ada:send("fdel " .. bo.id)
assert_eq(ada:expect("info").line, "info Friend deleted!")
assert_eq(ada:expect("finit").line, "finit")
assert_eq(bo:expect("finit").line, "finit")
