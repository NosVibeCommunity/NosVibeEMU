-- `rest` sits the player down or stands it up for the whole map to see, the player too (docs/spec/world/movement.md
-- §3); a player arriving sees it sitting.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")
bo:expect("in")

ada:send("rest 1 1 " .. ada.id)
for _, client in { ada, bo } do
    local rest = client:expect("rest")
    assert_eq({ rest.kind, rest.id, rest.sitting }, { 1, ada.id, true }, client.name)
end

local keeper = quick_login("keeper")
local ada_seen
for _, packet in keeper:received() do
    if packet.header == "in" and packet.name == "Ada" then
        ada_seen = packet
    end
end
assert_eq(ada_seen.sitting, true, "a newcomer sees Ada sitting")

ada:send("rest 1 1 " .. ada.id)
assert_eq(bo:expect("rest").sitting, false, "standing up again")
