-- `$shell`, `$runes`, `$cellon` and `$tattoo` (docs/spec/items/commands.md §3–§6): a game master sets the lines of a
-- worn or carried item and its tattoos; draws use the shard's generator and the answer lists what was drawn. Each
-- change of an item sends its line again (`equip` when worn, `ivn` in a pocket) and, when worn, the window that
-- changed. Refusals are red.
local s = quick_login("smith")
local function answer()
    local first = s:expect("say")
    local text = first.message
    for _, packet in s:received() do
        if packet.header == "say" then
            text = text .. ", " .. packet.message
        end
    end
    return first.color, text
end
local function ok(line, what)
    s:send(line)
    local color, text = answer()
    assert_eq(color, 12, what .. ": " .. text)
    return text
end
local function refused(line, what)
    s:send(line)
    local color, text = answer()
    assert_eq(color, 11, what .. ": " .. text)
end

-- A sword of rarity 1 (its draw table: one C line) worn, a ring worn, an armour in the pocket.
ok("$item 1 1 1", "the sword")
s:send("wear 0 0")
s:read_until("eq")
s:received()
ok("$item 30", "the ring")
s:send("wear 0 0")
s:read_until("eq")
s:received()
ok("$item 12", "the armour")

-- Shells: drawn from the content's table, set by hand, cleared.
local drawn = ok("$shell main random", "a random C line")
assert_eq(string.find(drawn, "Smith's worn main_weapon: shell level 1, 1 lines., c ", 1, true) ~= nil, true, drawn)
ok("$shell main set c 100 enhanced_damage:15", "enhanced damage 15 at level 100")
assert_eq(s:items().items[2].shell.lines, { { "c", 1, 15 } }, "the line kept (the armour in the pocket first, then the worn sword)")
-- Each line keeps its own grade (council Y4): without a grade, each line takes the lowest grade holding its value.
local mixed = ok("$shell main set level=100 lines=enhanced_damage:15,9:8", "a C line and a B line")
assert_eq(string.find(mixed, ", c enhanced_damage 15, b vs_plant 8", 1, true) ~= nil, true, mixed)
-- A grade with no option of the side draws nothing: refused before anything changes, the shell kept.
refused("$shell main random pvp", "no weapon option has a PvP range")
assert_eq(s:items().items[2].shell.lines, { { "c", 1, 15 }, { "b", 9, 8 } }, "the shell kept")
ok("$shell main clear", "cleared")
ok("$shell 0 set c 100 51:16", "an armour line on the armour in the pocket")
refused("$shell main set c 100 51:16", "an armour option on a weapon")
refused("$shell main set c 100 enhanced_damage:500", "a value outside the range")
refused("$shell main set pvp 100 enhanced_damage:15", "no range at that grade")
refused("$shell ring random", "not a weapon or armour")
refused("$shell hat random", "nothing worn there")
-- A name after the action is the player, not lines (PR #23 review): nobody of that name here.
refused("$shell main random Nobody", "the player Nobody")

-- Runes: a carving level and its lines; random; cleared; a level above the table's refused.
local carved = ok("$runes main 3", "carved to 3")
assert_eq(string.find(carved, "Smith's worn main_weapon: runes level 3,", 1, true) ~= nil, true, carved)
ok("$runes main random", "a random level")
ok("$runes main clear", "cleared")
refused("$runes main 4", "above the highest carving level")
refused("$runes ring 1", "not a weapon or armour")

-- Cellons: up to the jewel's slots, within the option's range at the highest cellon level.
ok("$cellon ring 0 90", "HP 90")
ok("$cellon ring 1 100", "MP 100")
refused("$cellon ring 0 80", "the jewel's two slots are full")
ok("$cellon ring clear", "cleared")
refused("$cellon ring 0 100", "above the highest level's range")
refused("$cellon main 0 80", "not a jewel")

-- Tattoos: two designs at most; the same design replaces; level 0 to 9.
ok("$tattoo 700 3", "design 900 at level 3")
ok("$tattoo 702 9", "design 901")
local replaced = ok("$tattoo 701 5", "701 replaces 700 (the same design)")
assert_eq(string.find(replaced, "(701) lv 5, ", 1, true) ~= nil and string.find(replaced, "(702) lv 9.", 1, true) ~= nil, true, replaced)
refused("$tattoo 1 1", "not a tattoo skill")
refused("$tattoo 700 10", "a level above 9")
ok("$tattoo clear 702", "one cleared")
ok("$tattoo clear", "both cleared")
assert_eq(s:items().tattoos, { nil, nil }, "no tattoo left")
