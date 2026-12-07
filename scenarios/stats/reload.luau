-- Reloads under a geared character (docs/spec/content/reload.md §5, the stats system's reconcilers): a worn item's
-- numbers, a shell option, a tattoo skill and a class constant change; each rebuilds the sheet of the players it
-- reaches and sends the window that changed, and `content.check` finds every sheet as the new version gives it.
-- Geared wears a sword with shell lines of options 1 and 2 and has the tattoos 700 and 702; Ada wears nothing.
local g = quick_login("geared")
local a = quick_login("ada")
g:received()
a:received()
local function main_min(client)
    return client:stats().window.main.min
end

-- A worn item's numbers: a new spear (main weapon, 5-9) on Geared's, which then becomes 50-90 (+45 on the attack).
local spear = [==[
[[item]]
id = 2002
name = 1
pocket = "equipment"
kind = "weapon"
slot = "main_weapon"
classes = ["adventurer"]
damage = [5, 9]
hit_rate = 3
]==]
assert_eq(content.edit({ ["items/02.toml"] = spear }).result, "applied", "the spear added")
local made = world.create_item("Geared", 2002)
g:read_until("ivn")
g:send("wear " .. made.slot .. " 0")
g:read_until("sc")
local before = main_min(g)
assert_eq(content.edit({ ["items/02.toml"] = spear:gsub("%[5, 9%]", "[50, 90]") }).result, "applied", "changed")
assert_eq(g:expect_next("sc").words[3], tostring(before + 45), "the window follows the spear")
a:expect_none("sc")
assert_eq(content.check().violations, {}, "every sheet is the version's")

-- The sword back on: a shell option removed makes its line inert (option 1: enhanced damage 180 gone).
g:send("wear " .. made.slot .. " 0")
g:read_until("sc")
before = main_min(g)
local shells = [==[
# Synthetic shell options, categories and draw tables (docs/spec/content/format.md §2, `upgrades/shells.toml`).

[[option]]
id = 9
text = 2
ranges = { c = [8, 10], b = [12, 20] }

[[option]]
id = 51
text = 3
ranges = { c = [50, 70] }

[[category]]
name = "c_weapon"
grade = "c"
options = [9]

[[category]]
name = "b_weapon"
grade = "b"
options = [9]

[[category]]
name = "c_armor"
grade = "c"
options = [51]

[[draw]]
shell = "full"
rarity = 1
lines = ["c_weapon"]

[[draw]]
shell = "full"
rarity = 2
lines = ["c_weapon", "b_weapon"]
chances = [100, 50]

[[draw]]
shell = "full"
armor = true
rarity = 1
lines = ["c_armor"]
]==]
assert_eq(content.edit({ ["upgrades/shells.toml"] = shells }).result, "applied", "option 1 removed")
assert_eq(g:expect_next("sc").words[3], tostring(before - 180), "the line is inert")
a:expect_none("sc")

-- A tattoo skill: 700's attack +10 becomes +40.
before = main_min(g)
local skills = [==[
# Synthetic skills (`[[skill]]`): a player skill, its upgrade, and three tattoo skills.

[[skill]]
id = 1
name = 1
description = [2]
kind = "player"
cast_id = 1
class = 0
range = 1
cooldown = 10
mp_cost = 5
effects = [{ bcard = "3.2", first = 10, cast = 1 }]

[[skill]]
id = 2
name = 3
kind = "upgrade"
upgrade_of = 1
cp_cost = 10
effects = [{ bcard = "3.2", first = 5 }]

[[skill]]
id = 700
name = 4
cast_id = 40
effects = [{ bcard = "3.1", first = 40 }]

[[skill]]
id = 701
name = 5
cast_id = 40
effects = [{ bcard = "3.1", first = 20 }]

[[skill]]
id = 702
name = 6
cast_id = 41
effects = [{ bcard = "3.2", first = 15 }]

# Combat test skills (task 5.6, invented numbers): an adventurer's two base skills (200 its basic attack, 201 with a
# cost, a cooldown and an attack it gives itself, cast 0), an area skill around its user, a magic skill with a cast
# time, and a passive skill.

[[skill]]
id = 200
name = 1
kind = "player"
cast_id = 0
class = 0
range = 1
cooldown = 5
hit_animation = 10
hit_effect = 4007

[[skill]]
id = 201
name = 1
kind = "player"
cast_id = 1
class = 0
range = 4
cooldown = 20
mp_cost = 10
hit_animation = 11
hit_effect = 4008
effects = [{ bcard = "3.1", first = 25, cast = 0 }]

[[skill]]
id = 202
name = 1
kind = "player"
cast_id = 2
class = 0
target = "self"
hit = "enemies_in_area"
area = 3
cooldown = 30
mp_cost = 15
hit_animation = 12
hit_effect = 4009

[[skill]]
id = 203
name = 1
kind = "player"
cast_id = 3
class = 0
attack = "magic"
element = "fire"
range = 6
cast_time = 10
cooldown = 40
mp_cost = 20
cast_animation = 21
cast_effect = 4100
hit_animation = 13
hit_effect = 4010

[[skill]]
id = 204
name = 1
kind = "passive"
class = 0
effects = [{ bcard = "3.1", first = 7 }]

# Council P5B (invented numbers): a skill of a special area (the target, then the enemies within 6 cells of it), and
# a buff aimed at "self or target" (card 4 on whom it is cast).

[[skill]]
id = 205
name = 1
kind = "player"
cast_id = 5
class = 0
hit = "special_area"
range = 2
area = 6
cooldown = 10
hit_animation = 14
hit_effect = 4011

[[skill]]
id = 206
name = 1
kind = "player"
cast_id = 6
class = 0
target = "self_or_target"
range = 4
cooldown = 30
hit_animation = 15
hit_effect = 4012
effects = [{ bcard = "25.1", first = 100, second = 4, cast = 1 }]

# Council P5B: a skill whose card goes to every target it hits (cast type 3: card 1).

[[skill]]
id = 209
name = 1
kind = "player"
cast_id = 9
class = 0
range = 2
cooldown = 10
hit_animation = 18
hit_effect = 4015
effects = [{ bcard = "25.1", first = 100, second = 1, cast = 3 }]

# Council P5B, monster skills (invented numbers): a debuff with a cast time (card 1 on its target), and a buff the
# monster casts on itself (card 4).

[[skill]]
id = 207
name = 1
kind = "monster"
affects = "debuff_for_enemies"
range = 3
cast_time = 10
cooldown = 50
mp_cost = 30
cast_animation = 22
cast_effect = 4101
hit_animation = 16
hit_effect = 4013
effects = [{ bcard = "25.1", first = 100, second = 1, cast = 1 }]

[[skill]]
id = 208
name = 1
kind = "monster"
target = "self"
affects = "buff_for_allies"
cooldown = 100
hit_animation = 17
hit_effect = 4014
effects = [{ bcard = "25.1", first = 100, second = 4 }]

[[skill]]
id = 210
name = 1
kind = "monster"
range = 5
cooldown = 10
mp_cost = 10000
hit_animation = 19
hit_effect = 4016

[[skill]]
id = 211
name = 1
kind = "monster"
hit = "enemies_in_area"
range = 5
area = 2
cooldown = 10
hit_animation = 20
hit_effect = 4017

# Phase 6 (task 6.1): specialist skills, tied to their card by `upgrade_type` (the card's `specialist.morph`): card
# 50's basic attack (300) and a skill opening at card level 4 (301), card 1051's basic attack (302); the partner card
# 1055's three skills by slot (310–312); the pet 40's own skill (320).

[[skill]]
id = 300
name = 1
kind = "player"
cast_id = 0
class = 32
range = 1
cooldown = 5
upgrade_type = 1

[[skill]]
id = 301
name = 1
kind = "player"
cast_id = 1
class = 32
range = 2
cooldown = 20
mp_cost = 10
upgrade_type = 1
specialist_level = 4
effects = [{ bcard = "3.2", first = 20, cast = 1 }]

[[skill]]
id = 302
name = 1
kind = "player"
cast_id = 0
class = 33
attack = "ranged"
range = 6
cooldown = 5
upgrade_type = 3

[[skill]]
id = 303
name = 1
kind = "player"
cast_id = 2
class = 32
attack = "dash"
range = 3
cooldown = 30
upgrade_type = 1

[[skill]]
id = 310
name = 1
kind = "partner"
cast_id = 0
range = 1
cooldown = 30
upgrade_type = 5
effects = [{ bcard = "3.2", first = 10, cast = 1 }]

[[skill]]
id = 311
name = 1
kind = "partner"
cast_id = 1
range = 3
cooldown = 40
upgrade_type = 5
effects = [{ bcard = "3.2", first = 15, cast = 1 }]

[[skill]]
id = 312
name = 1
kind = "partner"
cast_id = 2
range = 1
cooldown = 60
upgrade_type = 5

[[skill]]
id = 320
name = 1
kind = "partner"
range = 2
cooldown = 50
effects = [{ bcard = "3.2", first = 8, cast = 1 }]
]==]
assert_eq(content.edit({ ["skills/00.toml"] = skills }).result, "applied", "the tattoo skill changed")
assert_eq(g:expect_next("sc").words[3], tostring(before + 30), "+30 from the tattoo")
a:expect_none("sc")

-- A class constant: adventurers get +7 melee attack; both are adventurers. (Ada saw Geared's looks change: `eq`.)
a:received()
local ada = main_min(a)
before = main_min(g)
local classes = [==[
# The class constants of the base-stat formula (docs/spec/content/format.md §2, `classes.toml`; decision D63): the
# reference server's values, as the world settings are (not game data of the client).

[[class]]
class = "adventurer"
attack = { melee = 7 }

[[class]]
class = "swordsman"
growth = { melee = 8, ranged = 2 }
hit_rate = { melee = 15 }
hp = 8

[[class]]
class = "archer"
growth = { melee = 3, ranged = 6, magic = 1 }
attack = { ranged = 50 }
hit_rate = { melee = 15, ranged = 15 }
dodge = { melee = 10, ranged = 10 }
hp = 3
mp = 1

[[class]]
class = "mage"
growth = { ranged = 2, magic = 8 }
defence = { ranged = 20 }
dodge = { melee = 10 }
mp = 8

[[class]]
class = "martial_artist"
growth = { melee = 5, ranged = 3, magic = 2 }
attack = { ranged = 20 }
defence = { ranged = 10 }
dodge = { melee = 20, ranged = 10 }
hp = 5
mp = 2
]==]
assert_eq(content.edit({ ["classes.toml"] = classes }).result, "applied", "a class constant changed")
assert_eq(g:expect_next("sc").words[3], tostring(before + 7), "Geared's melee attack")
-- Ada's first rebuild cuts her stored MP 221 to the maximum 60 (PR #12, P1).
assert_eq(a:expect_next("stat").line, "stat 221 221 60 60 0 66816", "Ada's MP cut to its maximum")
assert_eq(a:expect_next("sc").words[3], tostring(ada + 7), "and Ada's")
assert_eq(content.check().violations, {}, "every sheet is the version's")

-- Back to the content as it was: every window as before.
content.reset()
assert_eq(content.check().violations, {}, "every sheet is the version's after the rollback")
