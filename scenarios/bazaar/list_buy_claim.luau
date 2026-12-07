-- NosBazaar across two channels (D167; docs/spec/bazaar/bazaar.md): Ada lists four of her ten materials at the NPC
-- (`n_run 60`, the listing fee 500 recomputed and paid); Bo, on the other channel, finds them (`c_blist`) and buys two:
-- he gets a new stack, pays 200, and Ada is told on her channel at once. Ada's own listings (`c_slist`) show two sold;
-- she claims: the two unsold come back onto her stack of six (merged into it: review R1-9), and the 200 less the 5 %
-- sale fee (190). Every answer is held until its save (with the listing's row) is stored; both audits are clean
-- throughout.
setup({ channels = 2 })
local ada = quick_login("ada", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3, channel = 2 })
ada:received()
bo:received()
world.command("player.gold", { amount = "10000", player = "Ada" })
world.command("player.gold", { amount = "10000", player = "Bo" })
world.create_item("Ada", 1200, 10)
ada:received()
bo:received()
time.advance(60000)
local escrowed = world.audit_realm().escrowed -- other scenarios' rows, on a live server

-- The window at the NPC.
ada:send("n_run 60 0 2 3")
assert_eq(ada:expect("wopen").line, "wopen 32 0 0", "no medal")
assert_eq(ada:expect_next("msg").message, "Please note that you can be attacked while you have the NosBazaar open.")

-- A wrong fee is refused (the client's own computation must match).
ada:send("c_reg 0 2 0 0 0 1 0 4 100 499 0")
assert_eq(ada:expect("info").line, "info The listing fee has changed. Try again.")
time.advance(1000)

-- Listed: four of the stack (a part: a new item number), the fee paid.
ada:send("c_reg 0 2 0 0 0 1 0 4 100 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
assert_eq(ada:expect_next("gold").line, "gold 9500 0", "the fee")
ada:expect("ivn")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit_realm().clean, true)
assert_eq(world.audit_realm().escrowed, escrowed + 1)

-- Bo searches on channel 2: the listing, its seller, four left at 100.
bo:send("n_run 60 0 2 3")
bo:expect("wopen")
bo:send("c_blist 0 0 0 0 0 0 0 0 0")
local found = bo:expect("rc_blist").line
local listing = string.match(found, "^rc_blist 0 (%d+)|")
assert(listing, found)
assert(string.find(found, "|Ada|1200|4|0|100|", 1, true), found)

-- Bo buys two at the price he saw: a new stack, 200 paid; Ada hears of it on her channel.
time.advance(1000)
bo:send("c_buy " .. listing .. " 1200 2 100")
assert_eq(bo:expect("rc_buy").line, "rc_buy 1 1200 Ada 2 100 0 0 0")
assert_eq(bo:expect_next("gold").line, "gold 9800 0")
bo:expect("ivn")
local sold = ada:expect("say")
assert_eq({ sold.color, sold.message }, { 12, "Your item 2x River Pebble has been sold in NosBazaar." })
assert_eq(world.audit("Bo").clean, true)
assert_eq(world.audit_realm().clean, true)

-- A changed price is refused at once (the offer was updated).
time.advance(1000)
bo:send("c_buy " .. listing .. " 1200 1 99")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0")
assert_eq(bo:expect_next("info").line, "info The offer has been updated. The purchase has been aborted.")

-- Ada's own listings: two of four sold, still for sale.
ada:send("c_slist 0 0")
local mine = ada:expect("rc_slist").line
assert(string.find(mine, "^rc_slist 0  0 " .. listing .. "|"), mine)
assert(string.find(mine, "|1200|2|4|0|100|1|", 1, true), mine)

-- The claim: the two unsold back onto her stack, 190 of the 200 (5 % sale fee).
ada:send("c_scalc " .. listing .. " 1200 2 4 100")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 100 2 4 10 190 1200")
assert_eq(ada:expect_next("gold").line, "gold 9690 0")
assert_eq(ada:expect("ivn").line, "ivn 2 0.1200.8.0", "onto her stack")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Bo").clean, true)
local realm = world.audit_realm()
assert_eq(realm.clean, true, "the listing's item went out and came back")
assert_eq(realm.escrowed, escrowed)
