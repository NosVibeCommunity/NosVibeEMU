-- A listing's end and the claim's refusals (D167; docs/spec/bazaar/bazaar.md §3, §5): after its day the listing is no
-- longer for sale (not found, not bought) and shows expired (status 3, −1 minutes) until claimed (kept: no storage
-- period). A claim with a full pocket for the unsold rest is refused (CS 11841, never a parcel), as is one whose gold
-- would pass the limit (CS 11835, never the bank); each refusal releases the listing, the claim then succeeds. The
-- listing limit (3 without a medal in the synthetic rules) and the items the bazaar does not take are refused.
setup({ channels = 2 })
local crammed = quick_login("crammed", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3, channel = 2 })
world.command("player.gold", { amount = "10000", player = "Crammed" })
world.command("player.gold", { amount = "10000", player = "Bo" })
time.advance(60000)
for _, client in ipairs({ crammed, bo }) do
    client:received()
    client:send("n_run 60 0 2 3")
    client:expect("wopen")
end

-- A medal (it cannot be dropped, but it may be listed) and two armours of the full equipment pocket listed: one
-- armour sells, the rest expires.
world.create_item("Crammed", 1272)
crammed:expect("ivn")
crammed:send("c_reg 0 0 0 0 0 1 0 1 700 500 0")
assert_eq(crammed:expect("rc_reg").line, "rc_reg 1")
time.advance(1000)
crammed:send("c_reg 0 0 1 0 0 1 0 1 900 500 0")
assert_eq(crammed:expect("rc_reg").line, "rc_reg 1")
time.advance(1000)
crammed:send("c_reg 0 1 0 0 0 1 0 1 50 500 0")
assert_eq(crammed:expect("rc_reg").line, "rc_reg 1", "the third listing")
time.advance(1000)
world.create_item("Crammed", 12)
crammed:expect("ivn")
crammed:send("c_reg 0 0 0 0 0 1 0 1 700 500 0")
assert_eq(
    crammed:expect("info").line,
    "info You cannot list any more items. (If you use a NosMerchant Medal you can list up to 100 items at the same time.)",
    "three at most without a medal"
)
time.advance(3000)
crammed:send("c_slist 0 0")
local mine = crammed:expect("rc_slist").line
local medal_item, dear = string.match(mine, "^rc_slist 0  0 (%d+)|%d+|1272|.- (%d+)|%d+|12|")
assert(medal_item and dear, "newest first, two a page: " .. mine)
time.advance(3000)
crammed:send("c_slist 1 0")
mine = crammed:expect("rc_slist").line
local cheap = string.match(mine, "^rc_slist 1  0 (%d+)|%d+|12|0|1|0|700|1|")
assert(cheap, mine)

-- Bo buys the cheaper armour; a day later the other has ended.
bo:send("c_buy " .. cheap .. " 12 1 700")
assert_eq(bo:expect("rc_buy").line, "rc_buy 1 12 Crammed 1 700 0 0 0")
crammed:expect("say")
time.advance(86400000)
bo:send("c_blist 0 0 0 0 0 0 0 0 1 12")
assert_eq(bo:expect("rc_blist").line, "rc_blist 0", "an ended listing is not for sale")
time.advance(1000)
bo:send("c_buy " .. dear .. " 12 1 900")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0")
crammed:send("c_slist 0 3")
local expired = crammed:expect("rc_slist").line
assert(string.find(expired, dear .. "|", 1, true), expired)
assert(string.find(expired, "|12|0|1|0|900|3|-1|0|", 1, true), expired)
time.advance(3000)
crammed:send("c_slist 0 2")
assert(string.find(crammed:expect("rc_slist").line, "|12|1|1|0|700|2|-1|0|", 1, true), "sold out")

-- The pocket full again: the expired armour cannot come back.
world.create_item("Crammed", 12)
crammed:expect("ivn")
crammed:send("c_scalc " .. dear .. " 12 1 1 900")
assert_eq(crammed:expect("rc_scalc").line, "rc_scalc 0 -1 -1 -1 -1 -1 ")
assert_eq(crammed:expect_next("info").line, "info There is not enough space in your inventory.")

-- The sold one holds 700: with the gold at the limit, its 665 would pass it.
world.command("player.gold", { amount = "999999500", player = "Crammed" })
crammed:expect("gold")
crammed:send("c_scalc " .. cheap .. " 12 0 1 700")
assert_eq(crammed:expect("rc_scalc").line, "rc_scalc 0 -1 -1 -1 -1 -1 ")
assert_eq(crammed:expect_next("info").line, "info You cannot accept the Gold as you would exceed the maximum Gold limit.")
assert_eq(world.audit_realm().clean, true)

-- Gold and room made: the claims go through (the sold one's item is gone, the others come back).
world.command("player.gold", { amount = "10000", player = "Crammed" })
crammed:expect("gold")
crammed:send("c_scalc " .. cheap .. " 12 0 1 700")
assert_eq(crammed:expect("rc_scalc").line, "rc_scalc 1 700 1 1 35 665 12")
crammed:send("c_scalc " .. medal_item .. " 1272 1 1 50")
assert_eq(crammed:expect("rc_scalc").line, "rc_scalc 1 50 0 1 0 0 1272")
crammed:send("b_i 0 17")
crammed:expect("dlg")
crammed:send("b_i^0^17^1")
crammed:expect_next("dlg")
crammed:send("b_i^0^17^2")
assert_eq(crammed:expect_next("ivn").line, "ivn 0 17.0.0.0.0", "a slot freed")
crammed:send("c_scalc " .. dear .. " 12 1 1 900")
assert_eq(crammed:expect("rc_scalc").line, "rc_scalc 1 900 0 1 0 0 12")
assert_eq(world.audit("Crammed").clean, true)
assert_eq(world.audit("Bo").clean, true)
assert_eq(world.audit_realm().clean, true)
