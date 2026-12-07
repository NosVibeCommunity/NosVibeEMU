-- A whole trade (D166; docs/spec/trade/exchange.md): the request and its dialog, the acceptance opening both windows
-- with `gbex`, each offer locked once sent and drawn in the other window (one space after every entry, the equipment's
-- included), `eqinfo 5` on the other side's items, the first confirmation waiting, the second moving both sides at
-- once: the sword keeps its number and values, a part of the potions is split off first, the gold moves net. Both
-- answers are held until the one joint save stores both; the audits are clean (D155, D156).
-- A live server's store holds the transfers of the scripts before: counted from here.
local start = world.audit_realm()
local ada = quick_login("ada")
local bo = quick_login("bo")
local sword = world.create_item("Ada", 1, 1, 5, 7)
world.command("item.runes", { slot = 0, level = "3", player = "Ada" })
world.create_item("Ada", 1001, 20)
world.create_item("Bo", 1002, 10)
world.command("player.gold", { amount = "300", player = "Ada" })
world.command("player.gold", { amount = "500", player = "Bo" })
time.advance(60000)
ada:received()
bo:received()

-- The request: a cancel box to Ada, the dialog to Bo (Yes `req_exc 2`, No `req_exc 5`).
ada:send("req_exc 1 " .. bo.id)
assert_eq(ada:expect("modal").line, "modal 0 You asked for a trade with Bo.")
assert_eq(
    bo:expect("dlg").line,
    string.format("dlg #req_exc^2^%d #req_exc^5^%d Player Ada [1(+0)Lv.] wants to trade with you.", ada.id, ada.id)
)
-- A second request while the first waits is ignored.
ada:send("req_exc 1 " .. bo.id)
bo:expect_none("dlg")
ada:expect_none("modal")

-- Accepted: both windows open, each with its `gbex` (no bank: 0, the gold carried, 0, 0).
bo:send("req_exc^2^" .. ada.id)
assert_eq(bo:expect("exc_list").line, "exc_list 1 " .. ada.id .. " -1")
assert_eq(bo:expect("gbex").line, "gbex 0 500 0 0")
assert_eq(ada:expect("exc_list").line, "exc_list 1 " .. bo.id .. " -1")
assert_eq(ada:expect("gbex").line, "gbex 0 300 0 0")

-- A confirmation before both offers is ignored.
ada:send("req_exc 3")
ada:expect_none("info")

-- Ada's offer: 100 gold, the sword (+7, rarity 5, rune level 3) and 5 of the 20 potions.
ada:send("exc_list 100 0 0 0 1 1 0 5")
assert_eq(bo:expect("exc_list").line, "exc_list 1 " .. ada.id .. " 100 0 0.0.1.5.7.3 1.1.1001.5.0")
-- Locked: a second offer changes nothing.
ada:send("exc_list 0 0")
bo:expect_none("exc_list")

-- Bo inspects Ada's items by their index; one past the end answers nothing.
bo:send("eqinfo 5 0")
local info = bo:expect("e_info")
assert_eq({ info.words[1], info.words[2], info.words[3], info.words[4] }, { "0", "1", "5", "7" }, "the sword's form")
bo:send("eqinfo 5 2")
bo:expect_none("e_info")
-- Ada sees nothing of Bo's before Bo registers.
ada:send("eqinfo 5 0")
ada:expect_none("e_info")

-- Bo's offer: 50 gold and 4 of its 10 materials.
bo:send("exc_list 50 0 2 0 4")
assert_eq(ada:expect("exc_list").line, "exc_list 1 " .. bo.id .. " 50 0 0.2.1002.4.0")

-- The first confirmation waits for the other.
ada:send("req_exc 3")
assert_eq(ada:expect("info").line, "info Waiting for Bo...")
bo:expect_none("exc_close")

-- The second: both sides at once, both answers after the joint save.
bo:send("req_exc 3")
assert_eq(ada:expect("exc_close").line, "exc_close 1")
assert_eq(ada:expect("gold").line, "gold 250 0", "300 - 100 + 50")
assert_eq(ada:expect("ivn").line, "ivn 0 0.0.0.0.0", "the sword gone")
assert_eq(ada:expect("ivn").line, "ivn 1 0.1001.15.0", "15 potions left")
assert_eq(ada:expect("ivn").line, "ivn 2 0.1002.4.0", "the materials received")
assert_eq(bo:expect("exc_close").line, "exc_close 1")
assert_eq(bo:expect("gold").line, "gold 550 0", "500 - 50 + 100")
assert_eq(bo:expect("ivn").line, "ivn 0 0.1.5.7.0.3", "the sword, its values kept")
assert_eq(bo:expect("ivn").line, "ivn 1 0.1001.5.0")
assert_eq(bo:expect("ivn").line, "ivn 2 0.1002.6.0")

-- The sword kept its number; the potions given are a new item split off Ada's stack.
local held = bo:items().items
assert_eq({ held[1].vnum, held[1].instance, held[1].rarity, held[1].upgrade }, { 1, sword.instance, 5, 7 })
assert(held[2].instance ~= ada:items().items[1].instance, "a part of a stack goes with a new number")

-- Both stored in one save: each character's trail and the transfers are clean.
local a = world.audit("Ada")
assert_eq({ a.clean, a.gold, a.items }, { true, 250, 2 })
local b = world.audit("Bo")
assert_eq({ b.clean, b.gold, b.items }, { true, 550, 3 })
local realm = world.audit_realm()
assert_eq({ realm.clean, realm.sent - start.sent, realm.received - start.received }, { true, 3, 3 })

-- The trade is over: Ada walks again.
ada:send("walk 13 6 0 14")
ada:expect_none("tp")
