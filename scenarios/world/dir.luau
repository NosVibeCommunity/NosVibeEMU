-- `dir` turns the player for the whole map to see, the player too (docs/spec/world/movement.md §4); a player
-- arriving sees it facing that way. A direction past 7 is dropped.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")
bo:expect("in")

ada:send("dir 6 1 " .. ada.id)
for _, client in { ada, bo } do
    local dir = client:expect("dir")
    assert_eq({ dir.kind, dir.id, dir.direction }, { 1, ada.id, 6 }, client.name)
end

ada:send("dir 8 1 " .. ada.id)
bo:expect_none("dir")

local keeper = quick_login("keeper")
local ada_seen
for _, packet in keeper:received() do
    if packet.header == "in" and packet.name == "Ada" then
        ada_seen = packet
    end
end
assert_eq(ada_seen.direction, 6, "a newcomer sees Ada facing 6")
