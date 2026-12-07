-- The mute (D160; docs/spec/chat/chat.md §7): `chat.mute` for some minutes stops every line the player writes (map
-- chat, whispers, speakers, friend chat): its map hears it say it was punished and it is told the time left in red;
-- the mute is saved with the character (an entry keeps it) and ends on its time or with `chat.unmute`.
local ada = quick_login("ada")
local bo = quick_login("bo")
world.create_item("Ada", 1271, 1)
ada:received()
bo:received()

local muted = world.command("chat.mute", { player = "Ada", minutes = 2 })
assert_eq(muted.player, "Ada")
assert_eq(ada:expect("msg").message, "You are muted.")

local function refused(line)
    ada:send(line)
    local said = bo:expect("say")
    assert_eq({ said.id, said.color, said.message }, { ada.id, 1, "I was a very naughty boy so I got punished!" })
    assert_eq(ada:expect("say").color, 1, "its own map line")
    assert_eq(ada:expect("say").color, 11, "the time left")
    bo:expect_none("spk")
end
refused("say hello")
refused("/Bo psst")
ada:send("guri 4 3 " .. ada.id .. " 0 loud")
ada:expect_none("ivn")
ada:received()
bo:received()
ada:send("btk " .. bo.id .. " hey")
assert_eq(ada:expect("say").message, "Remaining punishment duration: 00:02:00")
bo:expect_none("talk")

-- Saved: an entry keeps it.
ada:leave()
ada = login("ada")
bo:received()
ada:send("say still muted")
assert_eq(bo:expect("say").color, 1)

-- Over on its time.
time.advance(120001)
ada:send("say free again")
assert_eq(bo:expect("say").message, "free again")

-- Lifted by hand.
world.command("chat.mute", { player = "Ada", minutes = 10 })
world.command("chat.unmute", { player = "Ada" })
ada:received()
ada:send("say unmuted")
assert_eq(bo:expect("say").message, "unmuted")
