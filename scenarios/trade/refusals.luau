-- What a trade refuses (docs/spec/trade/exchange.md §2–§5): at the request, a side blocking trades (`gop 1`), a
-- blacklist either way, a side already trading; at the offer, a place listed twice (the reference's duplication),
-- bank gold, more gold than carried, an untradable item; at the transfer, an item made untradable by a reload since
-- it was listed, a side without room counted net (the slots its own items free count), a side that would end above the
-- most gold counted net (what it gives counts). Every refusal closes both windows and moves nothing.
-- A live server's store holds the transfers of the scripts before: counted from here.
local start = world.audit_realm()
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy", { map = 1, x = 13, y = 7 })
world.create_item("Ada", 1001, 5)
world.command("player.gold", { amount = "100", player = "Ada" })
ada:received()
bo:received()
cy:received()

local function open(a, b)
    a:send("req_exc 1 " .. b.id)
    b:expect("dlg")
    b:send("req_exc^2^" .. a.id)
    a:expect("gbex")
    b:expect("gbex")
    a:received()
    b:received()
end
local function closed(a, b)
    assert_eq(a:expect("exc_close").line, "exc_close 0")
    assert_eq(b:expect("exc_close").line, "exc_close 0")
end

-- Bo blocks trades: a red line to Ada, no dialog to Bo.
bo:send("gop 1 0")
bo:received()
ada:send("req_exc 1 " .. bo.id)
local blocked = ada:expect("say")
assert_eq({ blocked.color, blocked.message }, { 11, "User has blocked trades!" })
bo:expect_none("dlg")
bo:send("gop 1 1")
bo:received()

-- A blacklist, either way.
ada:send("blins " .. bo.id)
ada:received()
ada:send("req_exc 1 " .. bo.id)
assert_eq(ada:expect("info").line, "info This player is on your blacklist.")
bo:send("req_exc 1 " .. ada.id)
assert_eq(bo:expect("info").line, "info You have been blocked.")
ada:expect_none("dlg")
ada:send("bldel " .. bo.id)
ada:received()

-- Already trading: a third player's request is refused with a box.
open(ada, bo)
cy:send("req_exc 1 " .. ada.id)
assert_eq(cy:expect("modal").line, "modal 0 This player is already trading.")
ada:expect_none("dlg")

-- The same place listed twice (5 potions, offered as 5 and 5) closes the trade.
ada:send("exc_list 0 0 1 0 5 1 0 5")
closed(ada, bo)
bo:expect_none("exc_list")
-- Bank gold (no bank yet).
open(ada, bo)
ada:send("exc_list 0 1")
closed(ada, bo)
-- More gold than carried.
open(ada, bo)
ada:send("exc_list 101 0")
closed(ada, bo)
assert_eq(ada:expect("msg").message, "Not enough gold.")
-- An item that may not be traded.
local items = [==[
[[item]]
id = 9001
name = 12
pocket = "etc"
kind = "material"
flags = ["cannot_trade"]

[[item]]
id = 9002
name = 12
pocket = "etc"
kind = "material"
]==]
assert_eq(content.edit({ ["items/09.toml"] = items }).result, "applied")
world.create_item("Ada", 9001, 1)
world.create_item("Ada", 9002, 3)
ada:received()
bo:received()
open(ada, bo)
ada:send("exc_list 0 0 2 0 1")
closed(ada, bo)
assert_eq(ada:expect("msg").message, "Item can't be traded.")

-- Listed while tradable, made untradable by a reload before the confirmations: refused at the transfer.
open(ada, bo)
ada:send("exc_list 0 0 2 1 3")
bo:expect("exc_list")
bo:send("exc_list 0 0")
ada:expect("exc_list")
local untradable = string.gsub(items, "id = 9002\nname = 12\npocket = \"etc\"\nkind = \"material\"\n",
    "id = 9002\nname = 12\npocket = \"etc\"\nkind = \"material\"\nflags = [\"cannot_trade\"]\n")
assert_eq(content.edit({ ["items/09.toml"] = untradable }).result, "applied")
ada:received()
bo:received()
ada:send("req_exc 3")
ada:expect("info")
bo:send("req_exc 3")
closed(ada, bo)
assert_eq(ada:expect("msg").message, "Item can't be traded.")
bo:expect_none("ivn")
content.reset()
ada:received()
bo:received()

-- Room counted net: Crammed's equipment pocket is full, so a sword for nothing is refused (to Crammed) ...
local crammed = quick_login("crammed")
world.create_item("Ada", 1, 1)
ada:received()
crammed:received()
open(ada, crammed)
ada:send("exc_list 0 0 0 0 1")
crammed:expect("exc_list")
crammed:send("exc_list 0 0")
ada:expect("exc_list")
ada:send("req_exc 3")
ada:expect("info")
crammed:send("req_exc 3")
closed(ada, crammed)
assert_eq(crammed:expect("msg").message, "Not enough space in inventory!")
ada:expect_none("msg")
-- ... but a sword for one of its armours fits: the slot it gives is the slot it gets.
open(ada, crammed)
ada:send("exc_list 0 0 0 0 1")
crammed:expect("exc_list")
crammed:send("exc_list 0 0 0 5 1")
ada:expect("exc_list")
ada:send("req_exc 3")
crammed:send("req_exc 3")
assert_eq(crammed:expect("exc_close").line, "exc_close 1")
assert_eq(crammed:expect("ivn").line, "ivn 0 5.1.0.0.0.0", "the sword in the freed slot")
assert_eq(ada:expect("exc_close").line, "exc_close 1")
ada:received()
crammed:leave()

-- Gold counted net: Bo, 10 below the most gold, cannot take 50 for nothing (both told) ...
world.command("player.gold", { amount = "999999990", player = "Bo" })
bo:received()
open(ada, bo)
ada:send("exc_list 50 0")
bo:expect("exc_list")
bo:send("exc_list 0 0")
ada:expect("exc_list")
ada:send("req_exc 3")
ada:expect("info")
bo:send("req_exc 3")
closed(ada, bo)
assert_eq(ada:expect("msg").message, "Maximum amount of gold reached!")
assert_eq(bo:expect("msg").message, "Maximum amount of gold reached!")
-- ... but can when it gives 45 back: it ends 5 below.
open(ada, bo)
ada:send("exc_list 50 0")
bo:expect("exc_list")
bo:send("exc_list 45 0")
ada:expect("exc_list")
ada:send("req_exc 3")
bo:send("req_exc 3")
assert_eq(bo:expect("exc_close").line, "exc_close 1")
assert_eq(bo:expect("gold").line, "gold 999999995 0")
assert_eq(ada:expect("gold").line, "gold 95 0")

for _, name in { "Ada", "Bo", "Crammed" } do
    assert_eq(world.audit(name).clean, true, name)
end
local realm = world.audit_realm()
assert_eq({ realm.clean, realm.sent - start.sent }, { true, 2 })
