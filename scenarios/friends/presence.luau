-- Friends across channels (D162; docs/spec/social/friends.md §6, §7): a friend's login and logout reach its friends on
-- every channel (`finfo` and a yellow chat line); friend chat (`btk` → `talk`) reaches a friend on another channel,
-- tells the sender when the friend is offline (never kept), and refuses a character that is no friend.
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
ada:send("fins 1 " .. bo.id)
bo:expect("dlg")
bo:send(string.format("fins 2 %d", ada.id))
ada:expect("finit")
bo:expect("finit")

-- Bo moves to channel 2: a logout, then a login, for Ada.
bo:leave()
local out = ada:expect("say")
assert_eq({ out.color, out.message }, { 10, "Bo has logged out." })
assert_eq(ada:expect("finfo").status, bo.id .. ".0.Bo")
bo = login("bo", { channel = 2 })
assert_eq(bo.lists[1].line, string.format("finit %d|0|1|Ada", ada.id))
assert_eq(ada:expect("say").message, "Bo has logged in.")
assert_eq(ada:expect("finfo").status, bo.id .. ".1.Bo")

ada:send("btk " .. bo.id .. " hello^across")
assert_eq(bo:expect("talk").line, string.format("talk %d hello across", ada.id))
ada:expect_none("talk")

local cy = quick_login("cy")
ada:send("btk " .. cy.id .. " hi")
assert_eq(ada:expect("msg").message, "You are not friends!")
cy:expect_none("talk")

bo:leave()
ada:expect("finfo")
ada:send("btk " .. bo.id .. " are you there")
assert_eq(ada:expect("msg").message, "User is not connected.")

-- The maps the run opened idle out (live, the next scripts count the open maps).
ada:leave()
cy:leave()
time.advance(300000)
assert_eq(world.maps(), {}, "no map left open")
