-- Specialist cards (D138, D139, docs/spec/upgrades/specialists.md): the card upgrade at the NPC's card window
-- (n_run 12 9, `up_gr 9` and the scroll's `25`), a destruction that keeps the card destroyed and refused, the free
-- scroll's own window (`u_i`, `up_gr 35`), perfection (n_run 12 41, `up_gr 41`), the dragon gem on a +20 card, then
-- transformed with it: the +20 buff and the fire blessing, a wings item with its question (`c_mode`, `slinfo`).
-- Outcomes forced (upgrade.force) but one seeded attempt; the audit is clean after each. Synthetic tables:
-- specialists.toml (card 50 of group "first": souls 1235, stone 1237).
-- Card 9050 is the synthetic card 50 without its level and job level (the synthetic tables end at 10), worn and
-- transformed with at +20.
local card = [==[
[[item]]
id = 9050
name = 8
pocket = "specialist"
kind = "specialist"
slot = "specialist"
classes = ["swordsman"]
morph = 1
specialist = { morph = 0, points = 5, speed = 2 }
]==]
assert_eq(content.edit({ ["items/09.toml"] = card }).result, "applied", "the test card added")
local s = quick_login("specialist", { map = 1, x = 18, y = 3 })
s:received()
local function force(outcome)
    world.command("upgrade.force", { outcome = outcome, count = 1, player = "Spec" })
end
local function lines_with(header)
    local found = {}
    for _, packet in s:received() do
        if packet.header == header then
            table.insert(found, packet.line)
        end
    end
    return found
end
world.command("player.gold", { amount = "1000000", player = "Spec" })
-- Two cards 50 (specialist 0, 1), feathers, moons, souls, stones, the scroll, the free scroll, the gem, design 3's
-- wings.
world.create_item("Spec", 50)
world.create_item("Spec", 50)
world.create_item("Spec", 1233, 50)
world.create_item("Spec", 1234, 50)
world.create_item("Spec", 1235, 50)
world.create_item("Spec", 1237, 10)
world.create_item("Spec", 1236, 3)
world.create_item("Spec", 1241, 1)
world.create_item("Spec", 1239, 1)
world.create_item("Spec", 1247, 1)
s:received()

-- No window: nothing but the end of the working animation.
s:send("up_gr 9 6 0")
assert_eq(string.find(s:expect("guri").line, "guri 6 1 ", 1, true), 1, "the end of the working animation")
s:send("n_run 12 9 2 1")
assert_eq(s:expect("wopen").line, "wopen 9 0")

-- Success: +1, the step of +0 (2000 gold, a feather, a moon, the group's soul), the green pair, effect 3005.
force("success")
s:send("up_gr 9 6 0")
assert_eq(s:expect("gold").line, "gold 998000 0")
assert_eq(s:expect("eff").words[3], "3005")
assert_eq(s:expect("msg").line, "msg 0 Specialist Card upgraded successfully!")
assert_eq(s:expect("shop_end").line, "shop_end 1")
assert_eq(world.audit("Spec").clean, true, "audit after a success")

-- The scroll (`up_gr 25`): the destruction rolled, the card and its souls kept, the scroll spent, `shop_end 2`.
force("destroy")
s:send("up_gr 25 6 0")
assert_eq(s:expect("eff").words[3], "3004")
assert_eq(s:expect("msg").line, "msg 0 Specialist Card upgrading failed but item was saved.")
assert_eq(s:expect("shop_end").line, "shop_end 2")

-- Unprotected on the second card: destroyed, kept in its pocket; every later attempt refuses it.
force("destroy")
s:send("up_gr 9 6 1")
assert_eq(s:expect("msg").line, "msg 0 Specialist Card soul has been destroyed!")
s:send("up_gr 9 6 1")
assert_eq(s:expect("msg").line, "msg 0 You can't upgrade Specialist Card with a dead soul!")
assert_eq(world.audit("Spec").clean, true, "audit after a destroyed card")

-- The free scroll opens its own window and upgrades its own card for the scroll alone.
s:send(string.format("u_i 1 %d 1 1", s.id))
assert_eq(s:expect("wopen").line, "wopen 35 0")
force("success")
s:send("up_gr 35 6 0")
assert_eq(s:expect("msg").line, "msg 0 Specialist Card upgraded successfully!")
assert_eq(s:expect("shop_end").line, "shop_end 2")

-- Perfection: the roll, the points (one choice), the value (0: attack); the gold and a stone.
s:send("n_run 12 41 2 1")
assert_eq(s:expect("wopen").line, "wopen 41 0")
force("success")
force("0")
force("0")
s:send("up_gr 41 6 0")
assert_eq(s:expect("msg").line, "msg 0 Perfection successful: Attack +1")
assert_eq(world.audit("Spec").clean, true, "audit after a perfection")

-- One seeded attempt (no outcome forced) on a new card (specialist 2): the shard's generator decides; the transcript
-- holds what it drew.
world.create_item("Spec", 50)
s:received()
s:send("n_run 12 9 2 1")
s:expect("wopen")
s:send("up_gr 9 6 2")
s:expect("shop_end")
assert_eq(world.audit("Spec").clean, true, "audit after a seeded attempt")

-- A +20 card (specialist 3) takes the fire gem (main 2).
world.create_item("Spec", 9050, 1, nil, 20)
s:received()
s:send(string.format("u_i 1 %d 1 2 0 0 6 3", s.id))
assert_eq(s:expect("msg").line, "msg 0 The Specialist Card has been enchanted with a dragon element.")

-- Worn from its pocket and transformed: the +20 buff (card 25) and the fire blessing (card 8) last while transformed.
s:send(string.format("u_i 1 %d 6 3", s.id))
s:expect("equip")
s:send("sl 0")
time.advance(2000)
s:received()
s:send("sl 1")
local buffs = {}
for _, line in lines_with("bf") do
    table.insert(buffs, string.match(line, "^bf 1 %d+ %d+%.(%d+)%."))
end
table.sort(buffs)
assert_eq(buffs, { "25", "8" }, "the upgrade's buff and the blessing")

-- A wings item: the question, then design 3 (its wings item 1247 in `slinfo`), drawn in `c_mode`.
s:send(string.format("u_i 1 %d 1 3", s.id))
assert_eq(s:expect("qna").line, string.format("qna #u_i^1^%d^1^3^3 Do you want to change your specialist wings?", s.id))
s:send(string.format("#u_i^1^%d^1^3^3", s.id))
local mode = s:expect("c_mode")
assert_eq({ mode.words[4], mode.words[5] }, { "20", "3" }, "the card's upgrade and its new wings")
local info = s:expect("slinfo")
assert_eq({ info.words[#info.words - 2], info.words[#info.words - 1] }, { "1247", "0" }, "the wings item, no look")
assert_eq(world.audit("Spec").clean, true, "audit at the end")
