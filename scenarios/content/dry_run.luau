-- A dry run (`content.plan`, docs/spec/content/reload.md §6) shows what a change would touch and changes nothing;
-- its plan commits exactly what it showed, once.
setup({ channels = 2 })

-- The town's grid (synthetic-content/drawings/1.txt) with `cells` blocked.
local function town(cells)
    local rows = {
        "########################",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "#...####......####.....#",
        "#...####......####.....#",
        "#......................#",
        "#......................#",
        "#......................#",
        "########################",
    }
    for _, cell in cells do
        local x, y = cell[1], cell[2]
        local row = rows[y + 1]
        rows[y + 1] = string.sub(row, 1, x) .. "#" .. string.sub(row, x + 2)
    end
    return table.concat(rows, "\n") .. "\n"
end

local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")
local before = content.status()

-- The dry run of Bo's cell blocked: it shows what the change would touch and stages it; nothing changes.
local plan = content.plan({ ["grids/1.txt"] = town({ { 14, 6 } }) })
assert_eq(plan.result, "planned", "a dry run")
assert_eq(plan.version, before.version + 1, "the version it would be")
local blocked = {}
for _, shard in plan.impact do
    assert_eq(shard.state, "answered", "every shard answered")
    for _, character in shard.on_blocked_cells do
        table.insert(blocked, character)
    end
end
assert_eq(blocked, { bo.id }, "Bo would be moved")
bo:expect_none("tp")
ada:expect_none("tp")
local after = content.status()
assert_eq({ after.version, after.digest }, { before.version, before.digest }, "nothing changed")
assert_eq(after.plan.plan, plan.plan, "the plan is staged")
assert_eq(world.player("Bo").x, 14, "Bo stands where he stood")

-- Its plan commits exactly what it showed, once.
local applied = world.command("content.apply", { plan = plan.plan })
assert_eq({ applied.result, applied.version, applied.digest }, { "applied", plan.version, plan.digest }, "as shown")
assert_eq(bo:expect("tp").id, bo.id, "now Bo is moved")
local again = world.command("content.apply", { plan = plan.plan })
assert_eq(again.result, "refused", "a plan is committed once")
content.reset()

-- A reset drops the staged plan with the overlay it was made from: the plan of edits cleared is not usable after it
-- (the review of PR #10).
local staged = content.plan({ ["grids/1.txt"] = town({ { 3, 1 } }) })
assert_eq(staged.result, "planned", "another dry run")
content.reset()
local stale = world.command("content.apply", { plan = staged.plan })
assert_eq(stale.result, "refused", "a reset drops the staged plan")
