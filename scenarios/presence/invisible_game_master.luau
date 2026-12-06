-- A game master who turns invisible is in no player's view, and still sees everyone
-- (docs/spec/world/visibility.md §4).
local ada = quick_login("ada")
local keeper = quick_login("keeper")

-- Visible, a game master is seen like anyone, with its flag; it sees Ada.
local seen = ada:expect("in")
assert_eq({ seen.name, seen.gm_flag }, { "Keeper", 2 }, "Ada sees the game master")
assert_eq(find(keeper.join, "c_info").authority, 3, "the game master's own authority")
assert_eq(find(keeper.join, "in").name, "Ada", "the game master sees Ada")

-- Hiding: Ada gets its out, it gets its new look (eq, mode 6).
assert_eq(world.invisible("Keeper", true).invisible, true)
assert_eq(ada:expect("out").id, keeper.id, "Ada no longer sees it")
assert_eq(keeper:expect("eq").gm_mode, 6, "drawn as an invisible game master")

-- A player arriving is not told of it; it is told of the player.
local bo = quick_login("bo")
local seen_by_bo = {}
for _, packet in bo.join do
    if packet.header == "in" and packet.kind == 1 then
        table.insert(seen_by_bo, packet.name)
    end
end
assert_eq(seen_by_bo, { "Ada" }, "Bo sees Ada, not the game master")
assert_eq(keeper:expect("in").name, "Bo", "the game master sees Bo")
assert_eq(ada:expect("in").name, "Bo", "Ada sees Bo")

-- Showing again: every session of the map gets its in, with the appearing effect, itself too.
assert_eq(world.invisible("Keeper").invisible, false, "without a state, the other")
for _, client in { ada, bo, keeper } do
    local shown = client:expect("in")
    assert_eq({ shown.name, shown.gm_flag, shown.no_entry_effect }, { "Keeper", 2, false }, client.name)
end

-- Hidden again, it leaves the world unseen.
world.invisible("Keeper", true)
ada:expect("out")
bo:expect("out")
keeper:leave()
ada:expect_none("out")
bo:expect_none("out")
