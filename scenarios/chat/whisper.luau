-- Whispers (D160; docs/spec/chat/chat.md §3): `/Name text`, glued, found without case on every channel through the
-- realm. Across channels the sender's echo comes with a red notice of the receiver's channel and the receiver's line
-- ends with the sender's; on one channel neither. Nobody of that name: told in red, no echo.
setup({ channels = 2 })
local ada = quick_login("ada")
local cy = quick_login("cy")
local bo = quick_login("bo", { channel = 2 })
ada:received()
cy:received()

ada:send("/BO hi^there")
local echo = ada:expect("spk")
assert_eq({ echo.id, echo.speak_type, echo.name, echo.message }, { ada.id, 5, "Ada", "hi there" }, "the echo")
local notice = ada:expect("say")
assert_eq({ notice.color, notice.message }, { 11, "Sent to 'Bo' on channel 2." })
local got = bo:expect("spk")
assert_eq({ got.id, got.speak_type, got.name, got.message }, { ada.id, 5, "Ada", "hi there <Channel: 1>" })

-- One channel: no notice, no suffix.
ada:send("/cy same channel")
assert_eq(ada:expect("spk").message, "same channel")
ada:expect_none("say")
assert_eq(cy:expect("spk").message, "same channel")

-- Nobody of that name; oneself; no text.
ada:send("/Nobody hello")
assert_eq(ada:expect("say").message, "User is not connected.")
ada:expect_none("spk")
ada:send("/ada me")
ada:send("/Bo")
ada:expect_none("spk")
ada:expect_none("say")
bo:expect_none("spk")
