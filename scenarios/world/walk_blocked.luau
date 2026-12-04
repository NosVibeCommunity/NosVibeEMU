-- A walk onto a cell that is not walkable is refused, however near (docs/spec/world/movement.md §2.2): the
-- corridor's pillar on (20, 2), its wall, a cell past its last column. Each refusal is a `cond` and a `tp` back.
local ada = quick_login("ada", { map = 3, x = 14, y = 2 })

for _, cell in { { 20, 2 }, { 14, 0 }, { 40, 2 } } do
    ada:send(`walk {cell[1]} {cell[2]} 0 14`)
    ada:expect("cond")
    local back = ada:expect("tp")
    assert_eq({ back.x, back.y }, { 14, 2 }, `put back from ({cell[1]}, {cell[2]})`)
end

-- The cell beside the pillar is fine.
ada:send("walk 19 2 0 14")
ada:expect("cond")
ada:expect_none("tp")
