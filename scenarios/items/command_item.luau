-- `$item` (docs/spec/items/commands.md §2): a game master creates items into the first free slot of their pockets,
-- onto an equal stack first, a rarity bonus rolled with the shard's generator; the answer is green in the chat, a
-- refusal red. A player who is not a game master gets nothing.
local s = quick_login("smith")
local a = quick_login("ada")
s:received()
-- A whole answer: its chat lines joined by ", " (the generic form breaks lines between two pairs), everything after
-- them read.
local function said(client)
    local text = client:expect("say").message
    for _, packet in client:received() do
        if packet.header == "say" then
            text = text .. ", " .. packet.message
        end
    end
    return text
end

-- A sword into the equipment pocket, its `ivn` first.
s:send("$item 1")
assert_eq(s:expect_next("ivn").line, "ivn 0 0.1.0.0.0.0", "slot 0 of the equipment pocket")
local answer = said(s)
assert_eq(string.find(answer, 'pocket: equipment, slot: 0', 1, true) ~= nil, true, answer)

-- Ten potions into the etc pocket, then five more onto the same stack.
s:send("$item 1002 10")
assert_eq(s:expect_next("ivn").line, "ivn 2 0.1002.10.0", "a stack of 10")
said(s)
s:send("$item 1002 5")
assert_eq(s:expect_next("ivn").line, "ivn 2 0.1002.15.0", "onto it")
assert_eq(string.find(said(s), 'stacked: true', 1, true) ~= nil, true, "stacked")

-- Rarity and upgrade: a +13 sword of rarity 7 (the shard's generator rolls its bonus).
s:send("$item 1 1 7 13")
assert_eq(s:expect_next("ivn").line, "ivn 0 1.1.7.13.0.0", "rarity 7, +13")
assert_eq(string.find(said(s), 'values.bonus.min_damage: ', 1, true) ~= nil, true, "a damage bonus")
local items = s:items().items
assert_eq(#items, 3, "three items")
assert_eq({ items[2].rarity, items[2].upgrade }, { 7, 13 }, "kept as created")

-- For another player by name.
s:send("$item 8 player=Ada")
assert_eq(a:expect_next("ivn").line, "ivn 0 0.8.0.0.0.0", "Ada's bow")
said(s)

-- Refusals, red: an unknown item, an amount above the stack, a rarity out of range or on a potion, an upgrade
-- above +13, a pocket that does not exist for the name.
for _, line in { "$item 99999", "$item 1 2", "$item 1 1 9", "$item 1002 1 3", "$item 1 1 0 14", "$item 1 player=Nobody" } do
    s:send(line)
    local refusal = s:expect("say")
    assert_eq(refusal.color, 11, "red: " .. refusal.message)
    s:received()
end
s:expect_none("ivn")

-- A player gets nothing.
a:send("$item 1")
a:expect_none("say")
a:expect_none("ivn")
