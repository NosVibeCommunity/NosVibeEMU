-- A reload between the listing and the buy (D135): the listing is older than the shop's content, so the tab is
-- listed again and nothing is bought; the next buy pays the price shown.
local ada = quick_login("ada")
ada:received()
world.teleport("Ada", nil, 18, 3)
ada:expect("tp")
world.command("player.gold", { amount = "500", player = "Ada" })
ada:expect("gold")
ada:send("shopping 1 0 2 1")
ada:expect("n_inv")

local shop = [==[
[[shop]]
npc = 1
name = "Synthetic Goods"
sign = 1

[[shop.tab]]
tab = 1
items = [
    { item = 1, rarity = 1, upgrade = 2 },
    { item = 1200, price = 25 },
    { item = 12, price = 120 },
]

[[shop.tab]]
tab = 2
items = [{ item = 1243 }, { item = 75 }]
]==]
assert_eq(content.edit({ ["shops/1.toml"] = shop }).result, "applied")
ada:received()

ada:send("buy 2 1 1 1")
assert_eq(ada:expect("n_inv").line, "n_inv 2 1 0 100 0.0.1.1.2.55.0.0 2.1.1200.-1.25 0.2.12.0.0.120.0.0", "listed again")
ada:expect_none("gold")
ada:send("buy 2 1 1 1")
assert_eq(ada:expect("gold").line, "gold 475 0", "the new price")
assert_eq(world.audit("Ada").clean, true)
