-- `monster.search` (`$searchmonster`, `$searchmob`; D177): monsters and NPCs by a part of their English name.
local k = quick_login("keeper")
k:received()
local found = world.command("monster.search", { text = "moss" })
assert_eq({ found.matches[1].vnum, found.matches[1].name }, { 1, "Mossback" }, "by number")
assert_eq(found.count, #found.matches, "one page holds them")
k:send("$searchmob keeper")
assert_eq(k:expect("say").color, 12)
