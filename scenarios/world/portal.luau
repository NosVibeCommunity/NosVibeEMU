-- Taking a portal to another map (docs/spec/world/portals.md §2.2): the taker leaves the town (`c_map`, `mapout`),
-- joins the field on the portal's arrival cell with the field's portals (`gp`), and is saved there; the town sees it
-- go, the field sees it come. Portal 1 stands on (22, 6) of the town and leads to (3, 10) of the field.
local ada = quick_login("ada", { x = 21, y = 6, map = 1 })
local bo = quick_login("bo")
local cy = quick_login("cy", { map = 2, x = 10, y = 10 })
ada:expect("in")
time.advance(2000)

ada:send("preq")
local left = ada:expect("c_map")
assert_eq({ left.name_id, left.entering }, { 1001, false }, "leaving the town")
ada:expect("mapout")
local join = ada:expect_join()
local at = find(join, "at")
assert_eq({ at.map, at.x, at.y }, { 2, 3, 10 }, "on the arrival cell")
assert_eq(find(join, "c_map").name_id, 1002, "in the field")
local portals = {}
for _, packet in join do
    if packet.header == "gp" then
        table.insert(portals, { packet.x, packet.y, packet.destination, packet.portal })
    elseif packet.header == "in" and packet.kind == 1 then
        assert_eq(packet.name, "Cy", "Ada sees Cy")
    end
end
assert_eq(portals, { { 1, 10, 1, 3 }, { 30, 18, 4, 4 } }, "the field's portals, in order")

assert_eq(bo:expect("out").id, ada.id, "the town sees Ada go")
local came = cy:expect("in")
assert_eq({ came.name, came.x, came.y }, { "Ada", 3, 10 }, "the field sees Ada come")

ada:leave()
local again = login("ada")
local back = find(again.join, "at")
assert_eq({ back.map, back.x, back.y }, { 2, 3, 10 }, "saved in the field")
