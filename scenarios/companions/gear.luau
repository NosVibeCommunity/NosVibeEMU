-- A partner's equipment and card (docs/spec/items/equipment.md §6, docs/spec/companions/stats.md,
-- docs/spec/companions/partner-cards.md): `wear` with the partner's number moves a partner weapon onto it and its
-- window shows it; a player's sword is refused with the partner's message; `remove` gives the weapon back; `wear_pc`
-- puts its card on; `ps_op` learns the first slot's skill, once the card has the agility, at a rank the shard's seeded
-- generator rolls; `psl` transforms it after its bar (`pdelay`, then `c_mode 2` and the card's skill list `pski`);
-- `u_ps` aims the learned skill at a monster and its cooldown ends with `psr`; `stats.get` with `mate` shows the
-- partner's own sheet; turning back starts the card's cooldown (`psd`).
local a = quick_login("ada")
world.command("player.level", { level = 5, player = "Ada" })
local partner = world.command("mate.add", { vnum = 1, level = 5, kind = "partner", player = "Ada" })
world.create_item("Ada", 1080)
world.create_item("Ada", 1)
world.create_item("Ada", 1055)
a:received()

-- The partner weapon: on the partner, its window (`sc_n`) shows it.
a:send("wear 0 1")
a:expect("sc_n")
a:received()
-- A player's sword: refused, with the partner's message.
a:send("wear 1 1")
a:expect_none("sc_n")
a:received()
-- Taken off: back in the pocket.
a:send("remove 0 1")
a:expect("sc_n")
a:received()

-- Its card (in the specialist pocket, slot 0).
a:send("wear_pc 0 1")
a:expect("sc_n")
a:received()

-- Learning: the card has no agility; given it, the bar, then the first slot's skill at its rolled rank.
a:send("ps_op 0 0 0")
assert_eq(a:expect("modal").line, "modal 1 Your partner needs more agility points!", "agility first")
world.command("sp.set", { what = "agility", value = 100, player = "Ada" })
a:received()
a:send("ps_op 0 0 0")
assert_eq(a:expect("pdelay").line, "pdelay 5000 8 #ps_op^0^0^1", "the learning bar")
time.advance(5000)
a:received()
a:send("ps_op 0 0 1")
assert_eq(a:expect("modal").line, "modal 1 Your partner has learned a new skill!", "learned")
a:received()

-- The transformation after its bar: the card's look and its learned skill.
a:send("psl 0")
assert_eq(a:expect("pdelay").line, "pdelay 5000 3 #psl^1", "the bar")
time.advance(5000)
a:received()
a:send("psl 1")
assert_eq(a:expect("c_mode").line, "c_mode 2 " .. partner.mate .. " 7 0 0", "the card's look")
assert_eq(a:expect("pski").line, "pski 310 ", "the learned skill")
a:received()

-- The partner's own sheet.
local sheet = world.command("stats.get", { player = "Ada", mate = "partner" })
assert_eq({ sheet.mate, sheet.monster, sheet.level }, { "partner", 1, 5 }, "the partner's sheet")

-- Its skill at a monster in reach: the cooldown, then `psr`.
local spawned = world.command("monster.spawn", { vnum = 1, player = "Ada" })
a:received()
a:send("u_ps " .. partner.mate .. " 3 " .. spawned.monsters[1].id .. " 0 0 0")
time.advance(3500)
assert_eq(a:expect("psr").line, "psr 0", "ready again")
a:received()

-- Turning back: the card's cooldown.
a:send("psl 0")
assert_eq(a:expect("psd").line, "psd 30", "the cooldown")
a:received()

-- The monster spawned above is killed: left wandering, it would walk into another script's town on a live server
-- (council R1-15: its `mv` came between two packets `combat/revive` orders).
assert_eq(#world.command("monster.kill", { radius = 10, player = "Ada" }).killed, 1, "the spawned monster killed")
