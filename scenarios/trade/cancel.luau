-- The ends of a trade without a transfer (docs/spec/trade/exchange.md §2, §6): a declined request (yellow lines to
-- both), an expired one, `req_exc 4`, an open bazaar window closed at the acceptance and the bazaar and warehouse
-- refused, the walk held while trading, the inventory's moves refused, and a side that dies, leaves its map or leaves
-- the world: each closes both windows with `exc_close 0` and nothing moves.
local ada = quick_login("ada")
local bo = quick_login("bo")
world.create_item("Ada", 1001, 20)
ada:received()
bo:received()

local function open()
    ada:send("req_exc 1 " .. bo.id)
    bo:expect("dlg")
    bo:send("req_exc^2^" .. ada.id)
    ada:expect("gbex")
    bo:expect("gbex")
    ada:received()
    bo:received()
end

-- Declined: a yellow line to each; the invitation is gone.
ada:send("req_exc 1 " .. bo.id)
bo:expect("dlg")
bo:send("req_exc^5^" .. ada.id)
local refused = ada:expect("say")
assert_eq({ refused.color, refused.message }, { 10, "Player Bo refused your trade request." })
assert_eq(bo:expect("say").message, "Trade refused.")
bo:send("req_exc 2 " .. ada.id)
bo:expect_none("exc_list")

-- Expired after 60 s: accepting later does nothing.
ada:send("req_exc 1 " .. bo.id)
bo:expect("dlg")
time.advance(60000)
bo:send("req_exc 2 " .. ada.id)
bo:expect_none("exc_list")
ada:received()

-- Cancelled: both windows close.
open()
ada:send("req_exc 4")
assert_eq(ada:expect("exc_close").line, "exc_close 0")
assert_eq(bo:expect("exc_close").line, "exc_close 0")
-- Nothing to cancel any more.
ada:send("req_exc 4")
ada:expect_none("exc_close")

-- An open bazaar window (a medal: `c_skill` anywhere on a general map) closes at the acceptance, and nothing reopens
-- it while trading: neither `c_skill` nor the bazaar's or the family warehouse's actions do anything.
world.command("bazaar.medal", { player = "Ada", days = 1 })
ada:send("c_skill")
assert_eq(ada:expect("wopen").line, "wopen 32 2 24")
ada:received()
open()
ada:send("c_skill")
ada:expect_none("wopen")
ada:send("c_slist 0 0")
ada:expect_none("rc_slist")
ada:send("c_reg 0 1 0 0 0 1 0 5 100 500 0")
ada:expect_none("rc_reg")
ada:send("f_deposit 1 0 1 0")
ada:expect_none("f_stash")
ada:send("req_exc 4")
ada:expect("exc_close")
bo:expect("exc_close")

-- While trading, the walk is held (put back where it stands) and the potions do not move.
open()
ada:send("walk 13 6 0 14")
assert_eq(ada:expect("tp").line, "tp 1 " .. ada.id .. " 12 6 0", "put back")
assert_eq(bo:expect("tp").line, "tp 1 " .. ada.id .. " 12 6 0")
assert_eq(world.player("Ada").x, 12)
ada:send("mvi 1 0 5 3")
ada:expect_none("ivn")
ada:send("b_i 1 0")
ada:expect_none("dlg")
-- A registered offer, then a death: the trade closes, nothing moved.
ada:send("exc_list 0 0 1 0 5")
bo:expect("exc_list")
world.command("player.kill", { player = "Ada" })
ada:expect("exc_close")
assert_eq(bo:expect("exc_close").line, "exc_close 0")
-- The town revives 1.5 s later, at its save point.
for _ = 1, 16 do
    time.advance(100)
end
ada:read_until("revive")
-- The killing hit counts as combat: 10 s before the next trade.
time.advance(10000)
ada:received()
bo:received()
assert_eq(ada:items().items[1].amount, 20, "nothing moved")

-- A side that leaves its map.
open()
world.teleport("Bo", 2, 3, 3)
assert_eq(bo:expect("exc_close").line, "exc_close 0")
assert_eq(ada:expect("exc_close").line, "exc_close 0")
-- Not on the same map instance: no request.
ada:send("req_exc 1 " .. bo.id)
bo:expect_none("dlg")
ada:expect_none("modal")
world.teleport("Bo", 1, 14, 6)
ada:received()
bo:received()

-- A side that leaves the world.
open()
bo:leave()
assert_eq(ada:expect("exc_close").line, "exc_close 0")
ada:send("walk 13 6 0 14")
ada:expect_none("tp")
assert_eq(world.audit("Ada").clean, true)
