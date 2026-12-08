-- A player's own commands (docs/plan/commands.md, owner question 5): `$fl`, `$bl` and `$pinv` by name, through the
-- same paths as the client's `fins 1`, `blins` and `pjoin` (docs/spec/social/friends.md, groups.md); nobody of that
-- name: "User not found!" in the middle of the screen. The answer has no text: the systems' own lines speak, and no
-- chat line follows them.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:received()
bo:received()
cy:received()

-- What Ada's own lines bring, up to `header`: never a chat line (the answers have no text, docs/spec/toolkit/commands.md
-- §6: an empty field shows nothing).
local function answered(header)
    local got = ada:read_until(header)
    for _, packet in got do
        assert_eq(packet.header ~= "say", true, "no chat line: " .. packet.line)
    end
    return got[#got]
end

ada:send("$fl bo")
assert_eq(
    bo:expect("dlg").line,
    string.format("dlg #fins^2^%d #fins^0^%d Do you want to become friends with Ada?", ada.id, ada.id)
)
ada:expect_none("say")
ada:send("$pinv Bo")
assert_eq(bo:expect("dlg").line, "dlg #pjoin^3^" .. ada.id .. " #pjoin^4^" .. ada.id .. " Player Ada has sent you a group request.")
assert_eq(answered("info").line, "info Group request sent to player Bo.")
ada:send("$bl Cy")
assert_eq(answered("blinit").line, string.format("blinit %d|Cy", cy.id))
ada:send("$fl Nobody")
assert_eq(answered("msg").line, "msg 0 User not found!")
ada:expect_none("say")

-- A player's `$help` lists its own commands and nothing above its role (owner question 5; D172).
ada:send("$help")
local lines = {}
for _, packet in ada:read_until("say") do
    if packet.header == "say" then
        table.insert(lines, packet.message)
    end
end
for _, packet in ada:received() do
    if packet.header == "say" then
        table.insert(lines, packet.message)
    end
end
assert_eq(lines, {
    "Your commands (5); $help <command> or <topic> for more:",
    "World: unstuck",
    "Social: bl, fl, pinv",
    "Server: help",
})
ada:send("$help tp")
local refused = ada:expect("say")
assert_eq({ refused.color, refused.message }, { 11, "help: no command tp" }, "a higher command is unknown to a player")

-- Over MCP there is no player in game to act for.
local ok = pcall(world.command, "friend.add", { name = "Bo" })
assert_eq(ok, false, "in game only")
