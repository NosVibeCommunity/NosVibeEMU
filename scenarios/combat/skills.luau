-- The skill list and the quick bar (docs/spec/combat/skills.md §1, §2): `ski` at the world entry (the adventurer's
-- base skills; this fixture knows none yet), again after `$skill` (learned ones by cast ID, the passive one last) and
-- after `$tattoo` (the tattoo with its level before them); `qslot` for both bars at entry (before the map join: the
-- golden transcript holds them, with `ski`), `qset` both ways.
local b = quick_login("brawler")

b:send("$skill 204")
assert_eq(b:expect("ski").line, "ski 0 200 201 204", "the passive one")
b:send("$skill 203")
assert_eq(b:expect("ski").line, "ski 0 200 201 203 204", "by cast ID, the passive one last")
b:send("$skill 200")
assert_eq(b:expect("ski").line, "ski 0 200 201 200 203 204", "cast ID 0 first")
b:send("$tattoo 700 4")
assert_eq(b:expect("ski").line, "ski 0 200 201 700|4 200 203 204", "the tattoo before the skills")
b:send("$skill forget 203")
assert_eq(b:expect("ski").line, "ski 0 200 201 700|4 200 204", "forgotten")
b:send("$tattoo clear")
-- Its answer comes last (live, it may come after a plain read): waited for, past the earlier commands' answers.
repeat
until string.find(b:expect("say").line, "\"tattoos\":[null,null]", 1, true)

-- The quick bar: a skill on bar 0 slot 2, moved to slot 5, then removed.
b:send("qset 1 0 2 1 0")
assert_eq(b:expect_next("qset").line, "qset 0 2 1.1.0.0", "skill tab 1, cast ID 0")
b:send("qset 2 0 5 0 2")
assert_eq(b:expect_next("qset").line, "qset 0 2 0.-1.-1.0", "the slot it left, empty")
assert_eq(b:expect_next("qset").line, "qset 0 5 1.1.0.0", "where it went")
b:send("qset 3 0 5")
assert_eq(b:expect_next("qset").line, "qset 0 5 0.-1.-1.0", "removed")
b:send("qset 3 0 5")
b:expect_none("qset")
