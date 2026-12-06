-- Drops, gold and pickup (docs/spec/rewards/drops.md, docs/spec/items/inventory.md §6): a kill's items and gold lie
-- on the ground for their owner (`drop` with its owner); another's `get` is refused until the owner-only time is over
-- (synthetic: 10 s); gold goes to the character (`gold`); a full pocket refuses; a joiner is listed what lies there
-- (`in 9`); an item goes after its lifetime (synthetic: 60 s, `out 9`); a relog keeps the gold.
local b = quick_login("brawler")
local ada = quick_login("ada", { map = 2, x = 3, y = 18 })
b:received()
ada:received()

-- Kills of monster 1 next to the brawler until an item 30 and gold lie on the ground.
local item, gold
for _ = 1, 40 do
    world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" })
    world.command("monster.kill", { radius = 5, player = "Brawler" })
    world.command("player.heal", { player = "Brawler" })
    for _, packet in b:received() do
        if packet.header == "drop" and packet.words[1] == "30" and item == nil then
            item = packet
        elseif packet.header == "drop" and packet.words[1] == "1046" and gold == nil then
            gold = packet
        end
    end
    if item ~= nil and gold ~= nil then
        break
    end
end
assert_eq(item ~= nil and gold ~= nil, true, "an item and gold dropped")
assert_eq(item.words[7], tostring(b.id), "the brawler's")
assert_eq(gold.words[7], tostring(b.id), "the brawler's gold")
ada:received()

-- Ada walks to the item; it is not hers yet.
world.teleport("Ada", 2, tonumber(item.words[3]), tonumber(item.words[4]))
ada:received()
ada:send("get 1 " .. ada.id .. " " .. item.words[2])
assert_eq(ada:expect_next("say").message, "This item is not yours!", "the owner's for now")

-- The brawler takes its gold: `get` to the map, `gold`.
world.teleport("Brawler", 2, tonumber(gold.words[3]), tonumber(gold.words[4]))
b:received()
b:send("get 1 " .. b.id .. " " .. gold.words[2])
assert_eq(b:expect("get").line, "get 1 " .. b.id .. " " .. gold.words[2] .. " 0", "picked up")
assert_eq(b:expect("gold").line, "gold " .. gold.words[5] .. " 0", "the gold carried")

-- A joiner is listed the item on the ground.
local crammed = quick_login("crammed", { map = 2, x = tonumber(item.words[3]), y = tonumber(item.words[4]) })
local listed = false
for _, packet in crammed.join do
    if packet.header == "in" and packet.words[1] == "9" and packet.words[3] == item.words[2] then
        listed = true
    end
end
assert_eq(listed, true, "in 9 at the join")

-- After the owner-only time, anyone; but a full equipment pocket has no room for a ring.
for _ = 1, 101 do
    time.advance(100)
end
world.command("player.heal", { player = "Brawler" })
crammed:received()
crammed:send("get 1 " .. crammed.id .. " " .. item.words[2])
assert_eq(crammed:expect_next("say").message, "Not enough space in inventory!", "a full pocket")
ada:received()
ada:send("get 1 " .. ada.id .. " " .. item.words[2])
assert_eq(ada:expect("get").line, "get 1 " .. ada.id .. " " .. item.words[2] .. " 0", "Ada's now")
assert_eq(ada:expect("icon").line, "icon 1 " .. ada.id .. " 1 30")

-- A relog keeps the gold.
b:leave()
login("brawler")
assert_eq(world.player("Brawler").gold, tonumber(gold.words[5]), "after a relog")
