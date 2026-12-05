//! A small macro for the closed vocabularies of the model: each variant has a stable name, and the type lists every
//! variant in a fixed order, so the spec, the API and the tests enumerate them without a second list.

/// Declares a fieldless enum whose variants each have a stable name, with `ALL`, `COUNT`, `name`, `from_name` and
/// `index`.
macro_rules! named {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[doc = $doc:literal])* $variant:ident = $text:literal, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $( $(#[doc = $doc])* $variant, )*
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            /// The number of variants.
            pub const COUNT: usize = Self::ALL.len();

            /// The stable name (a contract of the stats API and the spec).
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => $text, )*
                }
            }

            /// What it is: its documentation, one sentence or a few (the stats schema, `docs/spec/stats/api.md`).
            #[must_use]
            pub const fn description(self) -> &'static str {
                match self {
                    $( Self::$variant => concat!($($doc),*), )*
                }
            }

            /// The variant of a stable name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|variant| variant.name() == name)
            }

            /// The position in [`Self::ALL`], for dense arrays.
            #[must_use]
            pub const fn index(self) -> usize {
                self as usize
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

pub(crate) use named;
