-- A player arriving is told of those already there in the order they came, each of them of the newcomer once; when
-- one leaves, everyone left is told (docs/spec/world/visibility.md §2-3).
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
bo:received()

local keeper = quick_login("keeper")
local names = {}
for _, packet in keeper:received() do
    if packet.header == "in" then
        table.insert(names, packet.name)
    end
end
assert_eq(names, { "Ada", "Bo" }, "in the order they came")
for _, client in { ada, bo } do
    assert_eq(client:expect("in").name, "Keeper", client.name)
    client:expect_none("in")
end

ada:leave()
assert_eq(bo:expect("out").id, ada.id, "Bo sees Ada go")
assert_eq(keeper:expect("out").id, ada.id, "the game master too")
