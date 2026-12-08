-- The `$` line's errors (decision D180, docs/spec/toolkit/commands.md §6): red, the name as typed first; arguments that
-- do not fit add the usage; an unknown command points at `$help`; a command above the role answers nothing; names are
-- read without case (D173).
local ada = quick_login("ada")
local keeper = quick_login("keeper")
ada:received()

keeper:send("$maps x")
local reason = keeper:expect("say")
assert_eq({ reason.color, reason.message }, { 11, "maps: too many arguments, from word 1" }, "why")
assert_eq(keeper:expect("say").message, "Usage: $maps [map]", "then the usage")

keeper:send("$nosuch 1")
local unknown = keeper:expect("say")
assert_eq({ unknown.color, unknown.message }, { 11, "Unknown command $nosuch. $help lists yours." })

keeper:send("$Pos Nobody")
assert_eq(keeper:expect("say").message, "Pos: player not found", "the command's error, the name as typed")

keeper:send("$POS")
local found = keeper:expect("say")
assert_eq({ found.color, found.message }, { 12, "Keeper: map 1 (10, 6), facing 2, channel 1." }, "any case")

-- Above the role: nothing at all, whatever the case.
ada:send("$TP 1 3 1")
ada:expect_none("say")
ada:expect_none("tp")
