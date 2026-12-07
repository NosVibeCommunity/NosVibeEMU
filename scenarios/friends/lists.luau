-- The lists at every entry (D162; docs/spec/social/friends.md §2): `finit` and `blinit` always, empty too (a
-- reference sent neither to a player without relations).
local ada = quick_login("ada")
assert_eq(#ada.lists, 2)
assert_eq(ada.lists[1].line, "finit")
assert_eq(ada.lists[2].line, "blinit")
