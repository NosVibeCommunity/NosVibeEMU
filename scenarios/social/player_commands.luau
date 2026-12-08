-- A player's own commands (docs/plan/commands.md, owner question 5): `$fl`, `$bl` and `$pinv` by name, through the
-- same paths as the client's `fins 1`, `blins` and `pjoin` (docs/spec/social/friends.md, groups.md); nobody of that
-- name: "User not found!" in the middle of the screen. The answer has no text: the systems' own lines speak.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:received()
bo:received()
cy:received()

ada:send("$fl bo")
assert_eq(
    bo:expect("dlg").line,
    string.format("dlg #fins^2^%d #fins^0^%d Do you want to become friends with Ada?", ada.id, ada.id)
)
ada:send("$pinv Bo")
assert_eq(bo:expect("dlg").line, "dlg #pjoin^3^" .. ada.id .. " #pjoin^4^" .. ada.id .. " Player Ada has sent you a group request.")
assert_eq(ada:expect("info").line, "info Group request sent to player Bo.")
ada:send("$bl Cy")
assert_eq(ada:expect("blinit").line, string.format("blinit %d|Cy", cy.id))
ada:send("$fl Nobody")
assert_eq(ada:expect("msg").line, "msg 0 User not found!")

-- Over MCP there is no player in game to act for.
local ok = pcall(world.command, "friend.add", { name = "Bo" })
assert_eq(ok, false, "in game only")
