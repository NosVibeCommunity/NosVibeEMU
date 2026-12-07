-- Changing a price (`c_mod`, D167, owner question 5): the first `c_mod` asks with the new listing fee (`qna`); the answer
-- charges it and changes the price in one save, and the seller's listings come again with the new price; a price over
-- the tier's unit limit is refused; once anything sold, the price is kept. The question takes no throttle, so Yes
-- clicked at once goes through; each request kind has its own throttle, so a purchase right after a search goes through,
-- and a second one inside the throttle is answered `rc_buy 0` (review R1-6). Claimed back at the end.
setup({ channels = 2 })
local ada = quick_login("ada", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3, channel = 2 })
ada:received()
bo:received()
world.command("player.gold", { amount = "10000", player = "Ada" })
world.command("player.gold", { amount = "10000", player = "Bo" })
world.create_item("Ada", 1200, 5)
ada:received()
bo:received()
time.advance(60000)
ada:send("n_run 60 0 2 3")
ada:expect("wopen")
ada:send("c_reg 0 2 0 0 0 1 0 5 100 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
ada:send("c_slist 0 0")
local listing = string.match(ada:expect("rc_slist").line, "^rc_slist 0  0 (%d+)|")
assert(listing)

-- The question: 5 at 300 is 1,500 in all, the fee 500.
time.advance(1000)
ada:send("c_mod " .. listing .. " 1200 5 300 0")
assert_eq(
    ada:expect("qna").line,
    "qna #c_mod^" .. listing .. "^0^0^300^1 Do you want to change the price to 300 gold? The listing fee is 500 gold."
)
-- Above the unit limit without a medal (1,000,000): refused.
ada:send("c_mod " .. listing .. " 1200 5 1000001 0")
assert_eq(ada:expect("info").line, "info Item price change failed. Try again.")

-- The answer, at once: the fee paid, the price changed, the listings again.
ada:send("c_mod " .. listing .. " 0 0 300 1")
assert_eq(ada:expect("gold").line, "gold 9000 0", "two fees of 500")
local mine = ada:expect("rc_slist").line
assert(string.find(mine, "|1200|0|5|0|300|1|", 1, true), mine)
assert_eq(world.audit("Ada").clean, true)

-- Bo buys one at the new price; then the price is kept.
bo:send("n_run 60 0 2 3")
bo:expect("wopen")
bo:send("c_blist 0 0 0 0 0 0 0 0 0")
bo:expect("rc_blist")
bo:send("c_buy " .. listing .. " 1200 1 300")
assert_eq(bo:expect("rc_buy").line, "rc_buy 1 1200 Ada 1 300 0 0 0", "the search does not hold the purchase back")
ada:expect("say")
bo:send("c_buy " .. listing .. " 1200 1 300")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0", "inside the purchase's throttle: refused, not dropped")
time.advance(1000)
ada:send("c_mod " .. listing .. " 0 0 200 1")
assert_eq(ada:expect("info").line, "info Item price change failed. Try again.")
ada:expect_none("gold")

ada:send("c_scalc " .. listing .. " 1200 4 5 300")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 300 1 5 15 285 1200")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Bo").clean, true)
assert_eq(world.audit_realm().clean, true)
