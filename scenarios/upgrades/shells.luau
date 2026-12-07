-- Shells (D148, docs/spec/upgrades/shells.md): a rainbow pearl identifies a shell (`guri 18 0`, `guri 204`), the shell
-- goes on a weapon after the client's question, the magic eraser clears it; the shell upgrade raises a heroic
-- weapon's lines (`req_info 14`, `su_suc`, `up_gr 104` in its modes), the solvent and the purifier lower them. Every
-- outcome is forced; the audit is clean at the end.
local s = quick_login("smith")
s:received()
local function force(outcome)
    world.command("upgrade.force", { outcome = outcome, count = 1, player = "Smith" })
end
local function use_on(pocket, slot, target)
    s:send(string.format("u_i 1 %d %d %d 0 0 0 %d", s.id, pocket, slot, target))
end

-- A sword of rarity 1 (equipment 0), a level-1 shell of rarity 1 (equipment 1), pearls (main 0), the eraser (main 1).
world.create_item("Smith", 1, 1, 1)
world.create_item("Smith", 1100, 1, 1, 1)
world.create_item("Smith", 1211, 3)
world.create_item("Smith", 1212, 1)
s:received()

-- Identify: the pearl asks for the shell, `guri 204` draws its lines (option 1 by weight, its lowest value).
s:send(string.format("u_i 1 %d 1 0", s.id))
assert_eq(s:expect("guri").line, string.format("guri 18 0 0 %d", s.id))
force("0")
force("0")
s:send("guri 204 0 1 0")
assert_eq(string.sub(s:expect("msg").line, 7), "Shell identified!")
local pearls = 0
for _, item in s:items().items do
    if item.vnum == 1211 then
        pearls += item.amount
    end
end
assert_eq(pearls, 2, "1 / 10 + rarity 1: one pearl")

-- Put it on the sword: the client asks first, then sends the answer.
use_on(0, 1, 0)
local question = s:expect("qna")
assert(string.find(question.line, "#u_i^1^", 1, true), question.line)
s:send(string.format("u_i 1 %d 0 1 1 1 0 0", s.id))
assert_eq(string.sub(s:expect("msg").line, 7), "Shell options have been added.")
s:received()

-- The magic eraser clears it.
use_on(1, 1, 0)
assert_eq(string.sub(s:expect("msg").line, 7), "The option has been erased.")
s:received()

-- The shell upgrade on a heroic sword (equipment 1) with two C lines; materials (etc), the premium and powerful
-- scrolls, solvent and purifier (main 1 to 4: the eraser's slot is free again).
world.create_item("Smith", 65)
world.command("item.shell", { slot = "1", action = "set", level = "100", lines = "1:12,9:4", player = "Smith" })
world.command("player.gold", { amount = "100000", player = "Smith" })
world.create_item("Smith", 1218, 40)
world.create_item("Smith", 1213, 1)
world.create_item("Smith", 1214, 1)
world.create_item("Smith", 1216, 1)
world.create_item("Smith", 1217, 1)
s:received()
s:send("req_info 14 1")
assert_eq(s:expect("su_suc").line, "su_suc 1 0 0 2 1.1.12.0 1.9.4.0 100")
-- The powerful scroll opens its window.
s:send(string.format("u_i 1 %d 1 2", s.id))
assert_eq(s:expect("guri").line, string.format("guri 12 1 %d 118 151", s.id))

-- Normal mode: success, the first eligible line.
force("success")
force("0")
s:send("up_gr 104 0 1 0")
assert_eq(s:expect("su_suc").line, "su_suc 2 0 1 2 1.1.12.1 1.9.4.0 100")
s:received()
-- Premium: a downgrade is protected; the scroll is spent.
force("downgrade")
s:send("up_gr 104 0 1 150")
assert_eq(string.sub(s:expect("msg").line, 7), "Shell upgrade failed, but protection prevented ruin.")
s:received()
-- The solvent lowers the last raised line, once.
use_on(1, 3, 1)
assert_eq(string.sub(s:expect("msg").line, 7), "Shell option downgraded.")
s:received()
-- Raised again, then purified.
force("success")
force("0")
s:send("up_gr 104 0 1 0")
s:expect("su_suc")
s:received()
use_on(1, 4, 1)
assert_eq(string.sub(s:expect("msg").line, 7), "Shell purified.")
s:received()
s:send("req_info 14 1")
assert_eq(s:expect("su_suc").line, "su_suc 1 0 0 2 1.1.12.0 1.9.4.0 100")
assert_eq(world.audit("Smith").clean, true)
