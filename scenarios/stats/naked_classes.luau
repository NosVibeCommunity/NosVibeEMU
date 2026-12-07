-- A naked character of each class at levels 1, 50 and 99 (docs/spec/stats/api.md §2; the base: docs/spec/stats/
-- sheet.md §2): the character window at the map join comes from the stat sheet. `stat` carries the HP and MP maxima
-- of the class and level, `cond` the class's base speed, `sc` the attacks and defences of the formula; `stats.get`
-- answers the same window.
local classes = { "adventurer", "swordsman", "archer", "mage", "martial_artist" }
for _, class in classes do
    for slot = 0, 2 do
        local c = quick_login("naked_" .. class, { slot = slot })
        local sc = find(c.join, "sc")
        local stat = find(c.join, "stat")
        local cond = find(c.join, "cond")
        local stats = c:stats()
        assert_eq(stats.schema, 1, "the answer's version")
        assert_eq(stats.class, class, "its class")
        local w = stats.window
        assert_eq({ stat.words[2], stat.words[4] }, { tostring(w.hp_max), tostring(w.mp_max) }, "stat's maxima")
        assert_eq(cond.words[5], tostring(w.speed), "cond's speed")
        assert_eq(sc.words[3], tostring(w.main.min), "sc's main attack")
        assert_eq(sc.words[16], tostring(w.defence.melee), "sc's melee defence")
        -- Nothing is worn: only the base contributes.
        for _, s in stats.stats do
            for _, source in s.sources do
                assert_eq(source.source.kind, "base", s.stat .. " comes from the base")
            end
        end
        c:leave()
    end
end

-- Level 1: 221 HP and 60 MP for every class (docs/spec/world/entry.md §2, D29). The `sc` is the formula's on the
-- synthetic class constants (invented); the real level-1 table is checked on the full content (testkit, `sheet.rs`).
local one = quick_login("naked_archer")
assert_eq(find(one.join, "stat").line, "stat 221 221 221 60 0 66816", "level 1: 221 HP, 60 MP (the stored MP is 221)")
assert_eq(find(one.join, "sc").line, "sc 1 0 45 45 33 0 0 0 0 10 10 21 0 0 0 5 19 5 22 5 0 0 0 0", "an archer")
