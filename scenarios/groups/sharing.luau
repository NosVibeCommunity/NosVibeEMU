-- A grouped kill (docs/spec/social/groups.md §7, docs/spec/rewards/drops.md §4, experience.md §6): the experience is
-- split between the members on the killer's map instance (`[groups]`: 69/120 of the level experience and 75/120 of
-- the job experience each for two, by level); drops shared by order go round the members on the instance only (Bo,
-- in town, never gets one), each told in yellow; shared with everyone, the killer owns a drop and any member may
-- pick it up at once; only the leader sets the mode.
local b = quick_login("brawler")
local ada = quick_login("ada", { map = 2, x = 3, y = 18 })
local bo = quick_login("bo")
for _, c in { b, ada, bo } do
    c:received()
end
local function group(inviter, invited)
    inviter:send("pjoin 1 " .. invited.id)
    invited:expect("dlg")
    invited:send("pjoin 3 " .. inviter.id)
    invited:expect("pinit")
end
group(b, ada)
group(b, bo)
assert_eq(world.command("group.list")[1].members, { "Brawler", "Ada", "Bo" })
for _, c in { b, ada, bo } do
    c:received()
end

-- Monster 1 (level 3, 12 experience, 4 job) killed by the brawler, Ada next to it, both level 1 (×2 low level): each
-- gets ⌊12 × 69/120 × 1 × 2 / 2⌋ × 2 = 12 and ⌊4 × 75/120⌋ × 2 = 4 (alone: 24 and 8); Bo, on another map, nothing.
world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
world.command("monster.kill", { radius = 5, player = "Brawler" })
local brawler, her, him = world.player("Brawler"), world.player("Ada"), world.player("Bo")
assert_eq({ brawler.level_xp, brawler.job_xp }, { 12, 4 }, "the killer's split")
assert_eq({ her.level_xp, her.job_xp }, { 12, 4 }, "Ada's split")
assert_eq({ him.level_xp, him.job_xp }, { 0, 0 }, "Bo is on another map")

-- By order: the drops go to the brawler, then Ada, then the brawler again (Bo is skipped), each told to every member.
local owners = {}
for _ = 1, 40 do
    world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
    world.command("monster.kill", { radius = 5, player = "Brawler" })
    world.command("player.heal", { player = "Brawler" })
    for _, packet in b:received() do
        if packet.header == "drop" then
            owners[#owners + 1] = packet.words[7]
        end
    end
    if #owners >= 4 then
        break
    end
end
assert_eq(#owners >= 4, true, "drops fell")
for n, owner in owners do
    assert_eq(owner, tostring(n % 2 == 1 and b.id or ada.id), "drop " .. n .. " by order")
end
local told = bo:expect("say")
assert_eq(told.color, 10, "a yellow line")
assert(string.find(told.message, "^%(Group%) %[%d+x .*%] for: Brawler$"), told.message)
for _, c in { b, ada, bo } do
    c:received()
end

-- Only the leader sets the share mode.
world.command("group.sharing", { mode = "everyone", player = "Ada" })
assert_eq(ada:expect("msg").line, "msg 0 You are not the group leader!")
world.command("group.sharing", { mode = "everyone", player = "Brawler" })
assert_eq(bo:expect("msg").line, "msg 0 Loot sharing: everyone")
assert_eq(world.command("group.list")[1].sharing, "everyone")
b:received()
ada:received()
bo:received()

-- Everyone: the killer's drop, which Ada picks up at once.
local item
for _ = 1, 60 do
    world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
    world.command("monster.kill", { radius = 5, player = "Brawler" })
    world.command("player.heal", { player = "Brawler" })
    for _, packet in b:received() do
        if packet.header == "drop" and packet.words[1] == "30" and item == nil then
            item = packet
        end
    end
    if item ~= nil then
        break
    end
end
assert_eq(item ~= nil, true, "an item dropped")
assert_eq(item.words[7], tostring(b.id), "the killer's")
assert(string.find(bo:expect("say").message, "for everyone$"), "shared with everyone")
world.teleport("Ada", 2, tonumber(item.words[3]), tonumber(item.words[4]))
ada:received()
ada:send("get 1 " .. ada.id .. " " .. item.words[2])
assert_eq(ada:expect("get").line, "get 1 " .. ada.id .. " " .. item.words[2] .. " 0", "a member picks it up at once")
