-- Companions (docs/spec/companions/entities.md): a pet and a partner given by command join their owner's team and
-- stand next to it (`in 2`, its control `ctl` and `cond`, the party list `pinit` and `pst`); the map sees them; the
-- client moves them (`ptctl` → `mv 2` to the others) and makes one speak (`say_p` → `say 2`); they follow their
-- owner across a map change (`out 2` to the map left) and come back with it after a relog; `n_run 4` sends one back
-- to the kennel after its bar.
local a = quick_login("ada")
local b = quick_login("bo")
a:received()

-- A pet: in the team, next to Ada (x + 1, y + 1).
local pet = world.command("mate.add", { vnum = 1, player = "Ada" })
assert_eq({ pet.kind, pet.slot, pet.in_team }, { "pet", 0, true }, "a pet in the team")
local drawn = a:expect("in")
assert_eq({ drawn.words[1], drawn.words[2], drawn.words[4], drawn.words[5] }, { "2", "1", "13", "7" }, "next to Ada")
assert_eq(a:expect_next("ctl").line, "ctl 2 " .. pet.mate .. " 3 0", "Ada drives it")
assert_eq(a:expect_next("cond").line, "cond 2 " .. pet.mate .. " 0 0 10", "free, its speed")
a:expect("pinit")
a:expect_next("pst")
assert_eq(b:expect("in").words[3], tostring(pet.mate), "Bo sees it")

-- A partner: next to Ada on the other side (x - 1, y + 1).
local partner = world.command("mate.add", { vnum = 30, kind = "partner", player = "Ada" })
assert_eq(a:expect("in").words[4], "11", "the partner west of Ada")
assert_eq(a:expect("pinit").words[1], "2", "the party list: both")
a:received()
b:received()
assert_eq(a:mate("partner").mate, partner.mate, "p:mate")

-- The client moves the pet: Bo sees the walk, Ada gets its `cond`.
a:send("ptctl 1 1 " .. pet.mate .. " 13 8")
assert_eq(a:expect_next("cond").line, "cond 2 " .. pet.mate .. " 0 0 10", "the owner's cond")
assert_eq(b:expect_next("mv").line, "mv 2 " .. pet.mate .. " 13 8 10", "the walk")
-- A blocked cell: nothing moves.
a:send("ptctl 1 1 " .. pet.mate .. " 5 3")
a:expect_next("cond")
b:expect_none("mv")

-- It speaks.
a:send("say_p " .. pet.mate .. " Woof")
assert_eq(b:expect_next("say").line, "say 2 " .. pet.mate .. " 2 Woof", "its line to the map")
a:received()

-- Ada leaves for the field: Bo sees both go, Ada's team stands next to her there.
world.command("player.teleport", { map = 2, x = 14, y = 8, player = "Ada" })
local outs = {}
for _, packet in b:received() do
    if packet.header == "out" and packet.words[1] == "2" then
        table.insert(outs, packet.line)
    end
end
assert_eq(outs, { "out 2 " .. partner.mate, "out 2 " .. pet.mate }, "they leave with Ada")
a:expect_join()
local there = a:mate("pet")
assert_eq(there.in_team and there.mate ~= nil, true, "the pet on the field")

-- A relog keeps them: the join draws them again.
a:leave()
local again = login("ada")
local mates = 0
for _, packet in again.join do
    if packet.header == "in" and packet.words[1] == "2" and packet.words[11] == "3" then
        mates = mates + 1
    end
end
assert_eq(mates, 2, "both mates at the join")

-- `n_run 4`: the question, the bar, then back to the kennel.
local id = again:mate("pet").mate
again:send("n_run 4 4 3 " .. id)
assert_eq(again:expect_next("qna").line, "qna #n_run^4^5^3^" .. id .. " Do you want to send your NosMate back to the Miniland?", "asked")
again:send("n_run 4 5 3 " .. id)
assert_eq(again:expect_next("delay").line, "delay 3000 10 #n_run^4^6^3^" .. id, "the bar")
time.advance(3000)
again:received()
again:send("n_run 4 6 3 " .. id)
assert_eq(again:expect("out").line, "out 2 " .. id, "it leaves the map")
assert_eq(again:expect("msg").line, "msg 0 Your NosMate has returned to the Miniland.", "the message")
assert_eq(again:mate("pet"), nil, "in the kennel")
