-- A walk that crosses a wall is refused, however short (docs/spec/world/movement.md §2.8). The scenario adds
-- a map of its own (map 8: a wall on column 11 from row 1 to row 10, open below it) and takes it away at the end.
-- Ada stands on (10, 2): (12, 2) is two cells away, but the way round the wall's foot is 18.8 cells, beyond 1.5 × her
-- tolerance of 10.6. Near the foot the way round is 4.8 cells: accepted.
local rows = { string.rep("#", 24) }
for y = 1, 12 do
    local middle = if y <= 10 then "#" else "."
    table.insert(rows, "#" .. string.rep(".", 10) .. middle .. string.rep(".", 11) .. "#")
end
table.insert(rows, string.rep("#", 24))
local before = content.status()
local report = content.edit({
    ["maps/wall.toml"] = '[[map]]\nid = 8\nname_id = 1008\nmusic = 8\nflags = ["base"]\n',
    ["grids/8.txt"] = table.concat(rows, "\n") .. "\n",
})
assert_eq(report.result, "applied", "the wall map is added")

local ada = quick_login("ada", { map = 8, x = 10, y = 2 })

ada:send("walk 12 2 0 14")
ada:expect("cond")
local back = ada:expect("tp")
assert_eq({ back.x, back.y }, { 10, 2 }, "put back west of the wall")

time.advance(2000)
ada:send("walk 10 9 0 14")
ada:expect("cond")
ada:expect_none("tp")

time.advance(2000)
ada:send("walk 12 9 0 14")
ada:expect("cond")
ada:expect_none("tp")
assert_eq({ world.player("Ada").x, world.player("Ada").y }, { 12, 9 }, "round the wall's corner")

ada:leave()
local reset = content.reset()
assert_eq({ reset.result, reset.digest }, { "applied", before.digest }, "the synthetic content again")
