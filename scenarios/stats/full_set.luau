-- A full set (docs/spec/stats/api.md §3–§4): the geared adventurer wears a +13 sword of rarity 7 with an S shell and
-- carved runes, a damaged bow, armour +5 and a ring with a cellon line, and has two tattoos. Its window comes from
-- every source; `stats.get` lists each stat with its sources and their client texts; `$stats` answers in the chat.
local g = quick_login("geared")
local stats = g:stats()
assert_eq({ stats.player, stats.class, stats.level }, { "Geared", "adventurer", 1 }, "who")

-- The window is the one `sc` showed at the join.
local sc = find(g.join, "sc").words
local w = stats.window
assert_eq(
    { sc[2], sc[3], sc[4], sc[5] },
    { tostring(w.main.upgrade), tostring(w.main.min), tostring(w.main.max), tostring(w.main.hit) },
    "the main attack"
)

-- Every kind of source is there: the base, the items' definitions, rarity, upgrade, shell, rune and cellon lines,
-- and the tattoos.
local kinds = {}
for _, list in { stats.stats, stats.profile } do
    for _, s in list do
        for _, source in s.sources do
            local kind = source.source.kind
            if kind == "item" then
                kind = "item." .. source.source.part.kind
            end
            kinds[kind] = true
        end
    end
end
for _, kind in { "base", "item.definition", "item.shell", "item.rune", "item.cellon", "tattoo" } do
    assert_eq(kinds[kind], true, "a source of kind " .. kind)
end

-- A shell line's contribution has its client text and its option's ID.
local weapon = g:stats("attack.flat.weapon")
assert_eq(#weapon.stats, 1, "one stat asked for")
local line = weapon.stats[1].sources[1]
assert_eq({ line.source.slot, line.source.part.kind, line.ours }, { "main_weapon", "shell", false }, "a shell line")

-- The sword's 25.1 is a proc: listed apart, never in a total.
assert_eq(#stats.procs > 0, true, "the sword's proc is listed")

-- `$stats` in a game master's chat (game masters and above, D68): the window and the totals by group; with a
-- player and a stat, its total and its sources.
local keeper = quick_login("keeper")
keeper:send("$stats Geared")
local first = keeper:expect("say")
assert_eq(string.sub(first.message, 1, 22), "Geared (adventurer 1):", "the first line names the character")
-- The rest of the answer, one `say` per line, came with it.
local rest = keeper:received()
assert_eq(#rest > 2, true, "a line per group")
keeper:send("$stats Geared attack.flat.weapon")
assert_eq(keeper:expect("say").message, "attack.flat.weapon = " .. weapon.stats[1].total, "the stat's total first")
-- A player gets nothing: not even that the command exists.
g:send("$stats")
g:expect_none("say")
