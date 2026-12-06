-- The card on the sheet, its skills and its experience (task 6.3; docs/spec/specialists/points.md, skills.md,
-- docs/spec/stats/sheet.md §3.7). Card 9050 is the synthetic card 50 in the equipment pocket (the `wear` packet's) and
-- without its level and job level (the synthetic tables end at 10): item morph 1, so its skills are 300 (its basic
-- attack), 301 (from card level 4) and the dash 303.
local card = [==[
[[item]]
id = 9050
name = 8
pocket = "equipment"
kind = "specialist"
slot = "specialist"
classes = ["swordsman"]
resistances = { fire = 5, water = 0, light = 0, dark = 3 }
morph = 1
specialist = { morph = 0, points = 5, speed = 2 }
]==]
assert_eq(content.edit({ ["items/09.toml"] = card }).result, "applied", "the test card added")

local p = quick_login("specialist")
world.create_item("Spec", 9050, 1, nil, 3)
p:send("wear 0 0")
p:expect("equip")
p:received()
local before = p:stats()

-- Transformed: the card's skills in `ski` (its basic attack twice first), the card's level in `lev`'s job fields.
p:send("sl 0")
time.advance(2000)
p:received()
p:send("sl 1")
assert_eq(p:expect("ski").line, "ski 0 300 300 300 303", "the card's skills: 301 opens at card level 4")
assert_eq(p:expect("lev").words[3], "1", "the card's level in the job fields")

-- The sheet's `specialist` source: the card's resistances and speed; no point spent yet.
local sheet = p:stats()
assert_eq(sheet.window.specialist.levels.attack, 0, "nothing spent")
assert_eq(sheet.window.specialist.free_points, 6, "level 1 at +3: the upgrade's 6")
assert_eq(sheet.window.speed - before.window.speed, 2, "the card's speed")

-- `slinfo`: the transport number `sl 10` names, the free points.
p:send("eqinfo 0 12")
local info = p:expect("slinfo")
local transport = info.words[22]
assert_eq(info.words[23], "6", "6 free points")

-- Spending: more than free is refused silently; then 5 on attack (level 5), `Points set.` and `slinfo` again.
p:send("sl 10 0 0 " .. transport .. " 7 0 0 0")
p:expect_none("slinfo")
p:send("sl 10 0 0 " .. transport .. " 5 0 0 0")
assert_eq(p:expect("msg").line, "msg 0 Points set.", "told")
local spent = p:expect("slinfo")
assert_eq(spent.words[23], "1", "1 point left")
assert_eq(spent.words[24], "5", "attack level 5")
local after = p:stats()
assert_eq(after.window.specialist.levels.attack, 5, "the sheet's attack level")
-- Attack level 5: 20 by the effect table, 5 from level 1's bonus.
assert_eq(after.window.main.min - sheet.window.main.min, 25, "the card's damage")

-- Card experience: a level up to 4 opens skill 301 (`ski` again and the message).
world.command("player.xp", { amount = 600, kind = "card", player = "Spec" })
assert_eq(p:expect("msg").line, "msg 0 Specialist level increased!", "the card's level up")
assert_eq(p:expect("ski").line, "ski 0 300 300 300 301 303", "301 opens at level 4")
assert_eq(p:expect("msg").line, "msg 0 You learned a new skill!", "told")
assert_eq(p:expect("lev").words[3], "4", "lev after the card's skills: card level 4")

-- A hit with the card's basic attack, explained; then the dash lands its caster on the cell it names.
local foe = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Spec" }).monsters[1].id
p:received()
local explained = world.command("combat.explain", { attacker = "Spec", target = tostring(foe), skill = 300 })
assert_eq(explained.schema, 1, "versioned")
-- The card's attack level (20) and level 1's bonus (5) are in the attack's range already: traced where they act
-- (`via = "profile"`, the card as the source), not added again (council P6A, S10).
local in_profile = 0
local sources = {}
for _, m in ipairs(explained.modifiers) do
	if m.via == "profile" and m.step == "base_flat" and m.target == "attack.flat.all" then
		in_profile += m.value
		table.insert(sources, m.source)
	end
end
assert_eq(in_profile, 25, "the card's flat attack, traced at the base attack")
table.sort(sources)
assert_eq(sources, { "specialist attack (9050)", "specialist attack bonus 1 (9050)" }, "its sources")
p:send("u_s 0 3 " .. foe)
p:expect("su")
time.advance(1000)
p:received()
p:send("u_s 2 3 " .. foe .. " 3 18")
local dash = p:expect("su")
assert_eq({ dash.words[9], dash.words[10] }, { "3", "18" }, "the dash's cell in su")
assert_eq(world.player("Spec").x, 3, "the caster moved")
world.command("monster.kill", { radius = 5, player = "Spec" })

-- Turning back: the character's own skills again.
time.advance(3000)
p:received()
p:send("sl 0")
assert_eq(p:expect("ski").line, "ski 0 220 221", "the swordsman's base skills")
