-- The windows an NPC opens (D133; docs/spec/npcs/windows.md): n_run 2 the upgrade window, 10 the jewellery window, 12
-- the window its argument names, each only for a button of its dialog or a service tab of its shop's sign (sign 1:
-- upgrade, rarity, jewellery, sum, specialist upgrade and perfection; council P7A N1), and within reach.
local ada = quick_login("ada")
ada:received()
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")

ada:send("n_run 2 0 2 1")
assert_eq(ada:expect("wopen").line, "wopen 1 0")
ada:send("n_run 10 0 2 1")
assert_eq(ada:expect("wopen").line, "wopen 3 0")
ada:send("n_run 12 7 2 1")
assert_eq(ada:expect("wopen").line, "wopen 7 0")
ada:send("n_run 12 41 2 1")
assert_eq(ada:expect("wopen").line, "wopen 41 0")

-- A window neither the dialog nor the sign offers (32, the bazaar), a kind no system handles, no NPC named: nothing.
ada:send("n_run 12 32 2 1")
ada:send("n_run 15 0 2 1")
ada:send("n_run 2 0")
ada:expect_none("wopen")

-- Out of reach: nothing; moving away closed nothing on the client, the server refuses at use.
world.teleport("Ada", nil, 12, 6)
ada:expect("tp")
ada:send("n_run 2 0 2 1")
ada:expect_none("wopen")
assert_eq(world.audit("Ada").clean, true)
