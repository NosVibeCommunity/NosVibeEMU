-- The content searches (D177; docs/spec/toolkit/commands.md §7): a case-insensitive part of the English name, or
-- `text=<number>`, by number, a page at a time (18 by default, `limit` up to 100, `page`); items, skills, buff cards.
local k = quick_login("keeper")
k:received()

local found = world.command("item.search", { text = "tattoo" })
assert_eq(found.count, 2, "two tattoo designs")
assert_eq(found.matches[1].name, "Fern Tattoo Design")
local page = world.command("item.search", { text = "TATTOO", limit = 1, page = 2 })
assert_eq({ page.count, page.page, page.pages, page.more, page.next_page }, { 2, 2, 2, 0, nil })
assert_eq(page.matches[1].name, "Wave Tattoo Design", "the second, by number")
assert_eq(world.command("item.search", { text = "1" }).matches[1].name, "Practice Sword", "a number")
assert_eq(world.command("item.search", { text = "nothing like it" }).count, 0)

assert_eq(world.command("skill.search", { text = "plain strike" }).matches[1].name, "Plain Strike")
assert_eq(world.command("buff.search", { text = "vigour" }).matches[1].name, "Vigour")

-- In game: a green answer; a trailing `page=` is the page.
k:send("$searchitem sword page=1")
assert_eq(k:expect("say").color, 12)
k:received()
-- The foot's hint works when the line began with a page: the trailing `page=` wins.
k:send("$searchitem 1 1 tattoo")
assert_eq(k:expect("say").message, "2 matches for \"tattoo\" (page 1 of 2):")
assert_eq(k:expect("say").message, "[" .. found.matches[1].vnum .. "] Fern Tattoo Design")
assert_eq(k:expect("say").message, "... 1 more: add page=2")
k:send("$searchitem 1 1 tattoo page=2")
assert_eq(k:expect("say").message, "2 matches for \"tattoo\" (page 2 of 2):")
assert_eq(k:expect("say").message, "[" .. page.matches[1].vnum .. "] Wave Tattoo Design")
-- A player may not.
local a = quick_login("ada")
a:received()
a:send("$searchitem sword")
a:expect_none("say")
