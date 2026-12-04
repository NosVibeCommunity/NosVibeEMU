-- Two map changes before the client reads either (council B S2): each `expect_join` returns one whole join, from its
-- `c_info` to the end of the step that joined the map, in both modes; the second starts after the first's end.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")

world.teleport("Ada", 3, 10, 2)
world.teleport("Ada", 1, 20, 11)
local first = ada:expect_join()
local at = find(first, "at")
assert_eq({ at.map, at.x, at.y }, { 3, 10, 2 }, "the corridor first")
assert_eq(first[#first].header, "gp", "the corridor's join ends with its portal")
local second = ada:expect_join()
at = find(second, "at")
assert_eq({ at.map, at.x, at.y }, { 1, 20, 11 }, "then the town again")
assert_eq(find(second, "in").name, "Bo", "with Bo on it")
