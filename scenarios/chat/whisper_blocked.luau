-- A whisper the receiver does not take (D160; docs/spec/chat/chat.md §3): whispers blocked (`gop 4 0`) or the sender
-- blacklisted: the sender is told in red and sees no echo (the receiver's checks come first: the references echoed
-- before them). A game master's whisper passes both, as a game master's line (`spk … 15`).
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo", { channel = 2 })
local cy = quick_login("cy")
local root = quick_login("root")
ada:received()
cy:received()
root:received()

bo:send("gop 4 0")
assert_eq(bo:expect("msg").message, "Whispers disabled")
ada:send("/Bo are you there")
assert_eq(ada:expect("say").message, "User has blocked private messages!")
ada:expect_none("spk")
bo:expect_none("spk")

cy:send("blins " .. ada.id)
assert_eq(cy:expect("blinit").line, "blinit " .. ada.id .. "|Ada")
ada:send("/Cy hello")
assert_eq(ada:expect("say").message, "This player is on your blacklist.")
ada:expect_none("spk")
cy:expect_none("spk")

-- The game master passes both.
root:send("/Bo hear me")
assert_eq(root:expect("spk").speak_type, 5, "its echo")
local got = bo:expect("spk")
assert_eq({ got.speak_type, got.name, got.message }, { 15, "Root", "hear me <Channel: 1>" })
root:send("/Cy and you")
assert_eq(cy:expect("spk").speak_type, 15)
