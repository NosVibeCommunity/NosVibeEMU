-- A trade's durability (D156; docs/spec/trade/exchange.md §5, docs/spec/economy/durability.md §6): both sides are
-- stored by one joint save or not at all. The database is down for the first write: both are told once, neither sees
-- the trade's outcome, nothing is stored, both are busy; the retry stores both and releases both answers. Then a side
-- leaves while its answer is held: its final save joins the joint save, both are stored, the other's answer shows,
-- and the next entry shows what it received. The audits are clean after each.
-- A live server's store holds the transfers of the scripts before: counted from here.
local start = world.audit_realm()
local ada = quick_login("ada")
local bo = quick_login("bo")
world.create_item("Ada", 1001, 10)
world.create_item("Bo", 1002, 10)
world.command("player.gold", { amount = "100", player = "Ada" })
time.advance(60000)
ada:received()
bo:received()

local function trade(offer_a, offer_b)
    ada:send("req_exc 1 " .. bo.id)
    bo:expect("dlg")
    bo:send("req_exc^2^" .. ada.id)
    ada:expect("gbex")
    bo:expect("gbex")
    ada:send(offer_a)
    bo:expect("exc_list")
    bo:send(offer_b)
    ada:expect("exc_list")
    ada:send("req_exc 3")
    ada:expect("info")
    bo:send("req_exc 3")
end

-- The joint save fails: each side is told once, nothing of the outcome shows.
world.fail_saves(1)
trade("exc_list 30 0 1 0 4", "exc_list 0 0 2 0 2")
assert_eq(ada:expect("say").message, "Saving is delayed; the result shows once it is stored.")
assert_eq(bo:expect("say").message, "Saving is delayed; the result shows once it is stored.")
ada:expect_none("exc_close")
bo:expect_none("exc_close")
assert_eq(world.audit_realm().sent - start.sent, 0, "nothing stored")
assert_eq(world.audit("Ada").clean, true)
-- Busy until it is stored: no new trade, no move.
ada:send("req_exc 1 " .. bo.id)
bo:expect_none("dlg")

-- The retry stores both: both answers show.
time.advance(10000)
assert_eq(ada:expect("exc_close").line, "exc_close 1")
assert_eq(ada:expect("gold").line, "gold 70 0")
assert_eq(bo:expect("exc_close").line, "exc_close 1")
assert_eq(bo:expect("gold").line, "gold 30 0")
for _, name in { "Ada", "Bo" } do
    assert_eq(world.audit(name).clean, true, name)
end
local realm = world.audit_realm()
assert_eq({ realm.clean, realm.sent - start.sent, realm.received - start.received }, { true, 2, 2 })
ada:received()
bo:received()

-- Again, and Bo leaves while the answers are held: its final save joins the joint save, which stores both.
world.fail_saves(1)
trade("exc_list 0 0 1 0 6", "exc_list 30 0")
ada:expect("say")
bo:expect("say")
bo:leave()
time.advance(10000)
assert_eq(ada:expect("exc_close").line, "exc_close 1", "released once both are stored")
assert_eq(ada:expect("gold").line, "gold 100 0")
for _, name in { "Ada", "Bo" } do
    assert_eq(world.audit(name).clean, true, name)
end
realm = world.audit_realm()
assert_eq({ realm.clean, realm.sent - start.sent, realm.received - start.received }, { true, 3, 3 })
bo = login("bo")
assert_eq(world.player("Bo").gold, 0)
local potions = 0
for _, item in bo:items().items do
    if item.vnum == 1001 then
        potions = potions + item.amount
    end
end
assert_eq(potions, 10, "4 and 6 received, stored with the trade")
