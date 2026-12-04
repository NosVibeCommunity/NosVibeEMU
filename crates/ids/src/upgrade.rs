//! The options of the upgrade systems: shell options, carved runes and cellon options, as the content numbers them
//! (`docs/spec/content/format.md`, the upgrade files).

use core::fmt;

macro_rules! option_id {
    ($(#[$doc:meta])* $name:ident($repr:ty)) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name($repr);

        impl $name {
            /// The ID of its number.
            #[must_use]
            pub const fn new(number: $repr) -> Self {
                Self(number)
            }

            /// The ID's number.
            #[must_use]
            pub const fn get(self) -> $repr {
                self.0
            }
        }

        impl From<$repr> for $name {
            fn from(number: $repr) -> Self {
                Self(number)
            }
        }

        impl From<$name> for $repr {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

option_id!(
    /// A shell option: the client's code of the option a shell line carries (`e_info` sends it with the line's value;
    /// 1 is "enhanced damage"). Source: reference server, shell effect type enum (codes 1–96).
    ShellOptionId(u8)
);

option_id!(
    /// A carved rune: the content's own number of a rune line (`upgrades/runes.toml`). The client knows a rune line by
    /// its BCard, which the rune names; the number is ours, so a line can be saved and reloaded by an ID.
    RuneId(u16)
);

option_id!(
    /// A cellon option: the client's code of the option a cellon line carries (0 maximum HP, 1 maximum MP, ...).
    /// Source: reference server, cellon type enum.
    CellonOptionId(u8)
);
