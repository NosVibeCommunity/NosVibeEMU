-- Companions in combat (docs/spec/companions/combat.md): the client orders its pet to attack (`suctl`): the owner
-- gets the effect and the pet's gauges, the map the hit (`su 2 ...`); `combat.explain` explains the pet's hit; the
-- monster hit by the pet fights back; the pet falls without a saver and goes to the kennel; with an
-- instant saver it comes back next to its owner after 1.5 s, the saver used.
local a = quick_login("ada", { map = 2, x = 14, y = 8 })
a:received()

-- A pet in the team, a monster next to Ada that stands still.
local pet = world.command("mate.add", { vnum = 1, player = "Ada" })
assert_eq(pet.in_team, true, "a pet in the team")
local spawned = world.command("monster.spawn", { vnum = 31, moves = "no", player = "Ada" })
local monster = spawned.monsters[1].id
a:received()

-- The order: the effect and the gauges to Ada, the basic attack (number 0, cooldown 10, animation 11) to the map.
a:send("suctl 0 1 " .. pet.mate .. " 3 " .. monster)
assert_eq(a:expect("eff").line, "eff 2 " .. pet.mate .. " 5005", "the attack effect to the owner")
assert_eq(a:expect_next("pst").words[2], tostring(pet.mate), "its gauges")
local hit = a:expect("su")
assert_eq(
    { hit.words[1], hit.words[2], hit.words[3], hit.words[4], hit.words[5], hit.words[6], hit.words[7] },
    { "2", tostring(pet.mate), "3", tostring(monster), "0", "10", "11" },
    "the pet's basic attack on the monster"
)
-- Within its cooldown: nothing.
a:send("suctl 0 1 " .. pet.mate .. " 3 " .. monster)
a:expect_none("su")

-- The pet's hit explained, without changing anything.
local explained = world.command("combat.explain", { attacker = "Ada", target = monster, skill = 0, mate = "pet" })
assert_eq(explained.schema, 1, "the explain's JSON")
assert_eq(string.sub(explained.hit, 1, 5), "mate ", "the hit is the pet's")

-- The monster fights back (the pet and Ada among its attackers).
time.advance(3000)
local fought = false
for _, packet in a:received() do
    if packet.header == "su" and packet.words[1] == "3" and packet.words[2] == tostring(monster) then
        fought = true
    end
end
assert_eq(fought, true, "the monster's hit")
world.command("monster.kill", { radius = 3, player = "Ada" })
a:received()

-- It falls without a saver: `die 2`, the messages (no delayed saver either), to the kennel with 1 HP.
world.command("mate.kill", { kind = "pet", player = "Ada" })
assert_eq(a:expect("die").words[2], tostring(pet.mate), "the pet dies")
assert_eq(string.sub(a:expect("msg").line, 1, 25), "msg 0 Not enough items - ", "no delayed saver")
assert_eq(a:expect("msg").line, "msg 0 NosMate went back to Miniland.", "the kennel")
assert_eq(a:mate("pet"), nil, "out of the team")

-- With an instant saver: back after 1.5 s, the saver used.
world.create_item("Ada", 1082)
local again = world.command("mate.add", { vnum = 1, player = "Ada" })
a:received()
world.command("mate.kill", { kind = "pet", player = "Ada" })
assert_eq(a:expect("die").words[2], tostring(again.mate), "the second pet dies")
assert_eq(a:expect("msg").line, "msg 0 NosMate revived by NosMate Guardian Angel.", "the saver")
a:expect_none("in")
time.advance(1500)
local back = a:expect("in")
assert_eq({ back.words[1], back.words[2] }, { "2", "1" }, "it comes back")
assert_eq(a:mate("pet").in_team, true, "in the team")
