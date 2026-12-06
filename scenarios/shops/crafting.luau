-- Crafting (D137; docs/spec/shops/crafting.md): at the town's NPC 1 (`n_run 14`, recipe 1 makes item 8 from 3 of 1003
-- and 2 of 1200), and with the producer item 1242 (recipe 2 makes 2 of 1201 from 5 of 1003 and the producer itself).
local ada = quick_login("ada")
ada:received()
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
world.create_item("Ada", 1003, 8)
world.create_item("Ada", 1200, 2)
world.create_item("Ada", 1242)
ada:received()

ada:send("n_run 14 0 2 1")
assert_eq(ada:expect("wopen").line, "wopen 27 0")
assert_eq(ada:expect("m_list").line, "m_list 2 8 -100")
ada:send("pdtse 1 8")
assert_eq(ada:expect("m_list").line, "m_list 3 1 1003 3 1200 2 -1")
ada:send("pdtse 0 8")
assert_eq(ada:expect("pdti").line, "pdti 11 8 1 0 0 0")
assert_eq(ada:expect("msg").line, "msg 0 You have crafted 1x Practice Bow.")
ada:send("pdtse 0 8")
ada:expect_none("pdti")

-- Out of reach the list is closed for the server.
world.teleport("Ada", nil, 12, 6)
ada:expect("tp")
ada:send("pdtse 1 8")
ada:expect_none("m_list")

-- The producer item: its window, its recipe, the item spent with the materials and the window closed.
ada:send("u_i 1 " .. ada.id .. " 1 1")
assert_eq(ada:expect("wopen").line, "wopen 28 1 0")
assert_eq(ada:expect("m_list").line, "m_list 2 1201")
ada:send("pdtse 0 1201")
assert_eq(ada:expect("pdti").line, "pdti 11 1201 2 0 0 0")
assert_eq(ada:expect("shop_end").line, "shop_end 0")
assert_eq(world.audit("Ada").clean, true)
