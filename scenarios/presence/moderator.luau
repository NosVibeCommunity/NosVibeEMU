-- A moderator is not a game master (docs/spec/world/entry.md §2): it enters drawn as a player, and the others see
-- it as one.
local ada = quick_login("ada")
local dee = quick_login("dee")
assert_eq(find(dee.join, "c_info").authority, 0, "no authority")
assert_eq(find(dee.join, "at").gm_flag, 0, "no game master flag")
assert_eq(find(dee.join, "eq").gm_mode, 0, "drawn as a player")
assert_eq(ada:expect("in").gm_flag, 0, "Ada sees a player")
