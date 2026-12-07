-- NosMerchant Medals (D167; docs/spec/bazaar/bazaar.md §2): `c_skill` needs one; a medal item gives its days (refused
-- while one is in force); `$medal` sets or clears one; a medal in force is announced at login, opens the window anywhere
-- on a general map with its tier and hours, and lists in the medal's tier (7 days, no unit price cap, its fee); a
-- specialist card is listed too (owner question 4) and found under its category with its information body; a medal
-- that ended closes the window at the next request. Every listing is claimed back at the end.
local ada = quick_login("ada")
ada:received()
world.command("player.gold", { amount = "100000", player = "Ada" })
ada:expect("gold")

ada:send("c_skill")
assert_eq(ada:expect("info").line, "info With the NosMerchant Medal you can use the NosBazaar on all general maps at any time.")

-- The medal item (main pocket, slot 0): seven days of a gold medal, the item spent.
world.create_item("Ada", 1272, 2)
ada:expect("ivn")
ada:send(string.format("u_i 1 %d 1 0", ada.id))
assert_eq(ada:expect("say").message, "The NosMerchant Medal is active for 7 days.")
assert_eq(ada:expect("ivn").line, "ivn 1 0.1272.1.0", "one spent")
ada:send(string.format("u_i 1 %d 1 0", ada.id))
assert_eq(ada:expect("info").line, "info A NosMerchant Medal is already active.")
ada:expect_none("ivn")

-- Anywhere on a general map: the window with the gold tier and its hours left.
ada:send("c_skill")
assert_eq(ada:expect("wopen").line, "wopen 32 2 168")
ada:expect_next("msg")

-- At login the medal is announced (saved with the character).
ada:leave()
ada = login("ada")
local announced = false
for _, packets in ipairs({ ada.join, ada:received() }) do
    for _, packet in ipairs(packets) do
        if packet.header == "say" and packet.message == "The NosMerchant Medal effect is active." then
            announced = true
        end
    end
end
assert_eq(announced, true, "the login notice")

-- `$medal`: 30 days.
assert(world.command("bazaar.medal", { player = "Ada", days = 30 }).medal_until)
ada:send("c_skill")
assert_eq(ada:expect("wopen").line, "wopen 32 2 720")

-- The medal's tier: a sword at 1,002,000 for 7 days (code 2), fee 3,507 (half a per mille a day, 2,000 steps).
world.create_item("Ada", 1, 1, 7, 6)
ada:expect("ivn")
time.advance(1000)
ada:send("c_reg 0 0 0 0 0 2 0 1 1002000 3507 1")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
assert_eq(ada:expect_next("gold").line, "gold 96493 0")

-- A specialist card (specialist pocket 6), unbound: listed for a day at 5,000 (the medal's least fee, 50).
world.create_item("Ada", 1051)
ada:expect("ivn")
time.advance(1000)
ada:send("c_reg 0 6 0 0 0 1 0 1 5000 50 1")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
assert_eq(ada:expect_next("gold").line, "gold 96443 0")

-- Found by category: the card under specialists (its information body inside), the sword under weapons.
time.advance(1000)
ada:send("c_blist 0 5 0 0 0 0 0 0 0")
local cards = ada:expect("rc_blist").line
assert(string.find(cards, "|Ada|1051|1|0|5000|1439|2|0|0|0|0|0|", 1, true), cards)
time.advance(1000)
ada:send("c_blist 0 1 0 1 8 7 1 0 0")
local swords = ada:expect("rc_blist").line
assert(string.find(swords, "|Ada|1|1|0|1002000|10079|2|0|7|6|0|0|", 1, true), swords)
assert(not string.find(swords, "1051", 1, true), swords)

-- The listings, newest first, with the medal mark.
ada:send("c_slist 0 0")
local mine = ada:expect("rc_slist").line
local card, sword = string.match(mine, "^rc_slist 0  0 (%d+)|.- (%d+)|")
assert(card and sword, mine)
assert(string.find(mine, "|1051|0|1|0|5000|1|1439|1|", 1, true), mine)

-- The medal cleared: the window it opened closes at the next request (CS 11844).
world.command("bazaar.medal", { player = "Ada", days = 0 })
time.advance(1000)
ada:send("c_blist 0 0 0 0 0 0 0 0 0")
assert_eq(ada:expect("info").line, "info Your NosMerchant Medal has expired. Close the NosBazaar menu and open it again.")
ada:expect_none("rc_blist")
ada:send("c_skill")
ada:expect("info")

-- Claimed back at the NPC: both items return whole, nothing sold.
world.teleport("Ada", 7, 9, 3)
ada:expect("at")
ada:send("n_run 60 0 2 3")
assert_eq(ada:expect("wopen").line, "wopen 32 0 0")
ada:send("c_scalc " .. card .. " 1051 1 1 5000")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 5000 0 1 0 0 1051")
ada:send("c_scalc " .. sword .. " 1 1 1 1002000")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 1002000 0 1 0 0 1")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit_realm().clean, true)
