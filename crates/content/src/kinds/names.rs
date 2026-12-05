//! The game codes of `ids` as content files write them: by name (`slot = "main_weapon"`, `classes = ["mage"]`).

use ids::{Class, EquipSlot, ItemKind, Pocket};
use serde::de::{self, Deserializer, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

/// A code written by its name.
pub(crate) trait Named: Copy + Sized + 'static {
    /// What a document calls it, in messages.
    const WHAT: &'static str;
    /// Every value.
    const ALL: &'static [Self];
    /// Its name.
    fn name(self) -> &'static str;
}

impl Named for EquipSlot {
    const WHAT: &'static str = "an equipment slot";
    const ALL: &'static [Self] = Self::ALL;
    fn name(self) -> &'static str {
        Self::name(self)
    }
}

impl Named for ItemKind {
    const WHAT: &'static str = "an item kind";
    const ALL: &'static [Self] = Self::ALL;
    fn name(self) -> &'static str {
        Self::name(self)
    }
}

impl Named for Pocket {
    const WHAT: &'static str = "a pocket";
    const ALL: &'static [Self] = Self::ALL;
    fn name(self) -> &'static str {
        Self::name(self)
    }
}

impl Named for Class {
    const WHAT: &'static str = "a class";
    const ALL: &'static [Self] = &[
        Self::Adventurer,
        Self::Swordsman,
        Self::Archer,
        Self::Mage,
        Self::MartialArtist,
    ];
    fn name(self) -> &'static str {
        class_name(self)
    }
}

/// A class's name in content files.
#[must_use]
pub const fn class_name(class: Class) -> &'static str {
    match class {
        Class::Adventurer => "adventurer",
        Class::Swordsman => "swordsman",
        Class::Archer => "archer",
        Class::Mage => "mage",
        Class::MartialArtist => "martial_artist",
    }
}

/// A code as a document field: deserialized from its name, serialized as it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name<T>(pub T);

impl<T: Named> Serialize for Name<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.name())
    }
}

impl<'de, T: Named> Deserialize<'de> for Name<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameVisitor<T>(core::marker::PhantomData<T>);

        impl<T: Named> Visitor<'_> for NameVisitor<T> {
            type Value = Name<T>;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(T::WHAT)
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Name<T>, E> {
                T::ALL
                    .iter()
                    .find(|value| value.name() == text)
                    .map(|&value| Name(value))
                    .ok_or_else(|| {
                        let names: Vec<&str> = T::ALL.iter().map(|value| value.name()).collect();
                        E::custom(format_args!(
                            "`{text}` is not {}; expected one of {}",
                            T::WHAT,
                            names.join(", ")
                        ))
                    })
            }
        }

        deserializer.deserialize_str(NameVisitor(core::marker::PhantomData))
    }
}
