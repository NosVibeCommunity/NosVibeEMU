-- Talking to an NPC (D131, D132; docs/spec/npcs/dialogs.md): the town's NPC (placement 1, client ID 1, on (20, 2))
-- answers its dialog within reach (5 cells), nothing from farther; a player's shop and an absent NPC say nothing.
local ada = quick_login("ada")
ada:received()

-- Ada stands on (12, 6): 8 cells away.
ada:send("npc_req 2 1")
ada:expect_none("npc_req")

world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
ada:send("npc_req 2 1")
assert_eq(ada:expect("npc_req").line, "npc_req 2 1 100", "the placement's dialog")

ada:send("npc_req 1 1")
ada:send("npc_req 2 99")
ada:expect_none("npc_req")

-- What the NPC offers, as the content has it.
local npc = world.command("npc.inspect", { npc = 1 })
assert_eq(npc.dialog, 100)
assert_eq(npc.known, true)
assert_eq(npc.shop.name, "Synthetic Goods")
assert_eq(#npc.runs, 2, "dialog 100's runs: the partner conversion and the crafting list")
assert_eq(npc.shopping[1], 1, "its shopping button names the sign")
assert_eq(#npc.shop.services, 8, "sign 1's services: the item tabs and the service windows")
assert_eq(world.audit("Ada").clean, true)
