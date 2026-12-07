//! The parts of the content as types, and the declarations that let a reader see them (`docs/spec/content/reload.md`
//! §3, decision D38).
//!
//! A reader declares what it reads with [`crate::declare_reads!`]: the macro makes a marker type that implements
//! [`ReadsNow`] or [`ReadsPinned`] for each declared part and [`Declared`] with the whole list. A [`crate::View`]'s
//! accessors exist only where its marker implements the part's trait, so an undeclared read does not compile; each
//! accessor also checks at compile time that the part is in the list the reader registers ([`Declared::READS`]), so a
//! trait implemented by hand cannot widen the reads either.

use crate::reload::{ContentPart, ReadDeclaration};

mod sealed {
    pub trait Sealed {}
}

/// A part of the content as a type: one zero-sized marker per [`ContentPart`].
pub trait Part: sealed::Sealed {
    /// The part.
    const PART: ContentPart;
}

macro_rules! parts {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name;

        impl sealed::Sealed for $name {}

        impl Part for $name {
            const PART: ContentPart = ContentPart::$name;
        }
    )*};
}

parts!(
    /// [`ContentPart::MapGrid`]: grids and client maps.
    MapGrid,
    /// [`ContentPart::MapAttributes`]: names, music, flags, linked maps.
    MapAttributes,
    /// [`ContentPart::Portals`].
    Portals,
    /// [`ContentPart::WorldSettings`]: the world settings but the base speeds.
    WorldSettings,
    /// [`ContentPart::BaseSpeed`].
    BaseSpeed,
    /// [`ContentPart::ItemStats`].
    ItemStats,
    /// [`ContentPart::ItemAttributes`].
    ItemAttributes,
    /// [`ContentPart::Cards`].
    Cards,
    /// [`ContentPart::Skills`].
    Skills,
    /// [`ContentPart::Monsters`].
    Monsters,
    /// [`ContentPart::Shells`].
    Shells,
    /// [`ContentPart::Runes`].
    Runes,
    /// [`ContentPart::Cellons`].
    Cellons,
    /// [`ContentPart::Tattoos`].
    Tattoos,
    /// [`ContentPart::BaseStats`].
    BaseStats,
    /// [`ContentPart::Formula`].
    Formula,
    /// [`ContentPart::Texts`].
    Texts,
    /// [`ContentPart::Spawns`].
    Spawns,
    /// [`ContentPart::Drops`].
    Drops,
    /// [`ContentPart::Progression`].
    Progression,
    /// [`ContentPart::SpecialistRules`].
    SpecialistRules,
    /// [`ContentPart::CompanionRules`].
    CompanionRules,
    /// [`ContentPart::Dialogs`].
    Dialogs,
    /// [`ContentPart::Shops`].
    Shops,
    /// [`ContentPart::Recipes`].
    Recipes,
    /// [`ContentPart::UpgradeRules`].
    UpgradeRules,
    /// [`ContentPart::SocialRules`].
    SocialRules,
    /// [`ContentPart::FamilyRules`].
    FamilyRules,
    /// [`ContentPart::BazaarRules`].
    BazaarRules,
);

/// A reader's declaration of what it reads, as a type ([`crate::declare_reads!`]).
pub trait Declared: 'static {
    /// Every part it reads with its policy, each part once.
    const READS: &'static [ReadDeclaration];
}

/// The reader reads part `P` at the current version: declared `ReadAtUse` or `Reconcile`.
pub trait ReadsNow<P: Part>: Declared {}

/// The reader reads part `P` at a version it pinned: declared `Pin`.
pub trait ReadsPinned<P: Part>: Declared {}

/// Declares what a reader (a system, the engine) reads: a marker type implementing [`ReadsNow`] or [`ReadsPinned`] for
/// each part and [`Declared`] with the list. A part declared twice does not compile, nor does an unknown part or
/// policy.
///
/// ```
/// content::declare_reads!(
///     /// What the portals system reads.
///     pub struct Reads {
///         Portals: Reconcile,      // keeps the clients' gp lists
///         MapGrid: ReadAtUse,      // destinations
///         WorldSettings: ReadAtUse // reach and cooldown
///     }
/// );
/// use content::Declared;
/// assert_eq!(Reads::READS.len(), 3);
/// ```
///
/// A view of a part the reader did not declare does not compile:
///
/// ```compile_fail
/// content::declare_reads!(struct Reads { MapGrid: ReadAtUse });
/// fn music(view: content::View<'_, Reads>) -> Option<u32> {
///     view.map(ids::MapId::new(1)).map(content::MapDef::music)
/// }
/// ```
///
/// Nor does a part declared twice:
///
/// ```compile_fail
/// content::declare_reads!(struct Reads { MapGrid: ReadAtUse, MapGrid: Pin });
/// ```
#[macro_export]
macro_rules! declare_reads {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($part:ident : $policy:ident),* $(,)? }
    ) => {
        $(#[$meta])*
        #[doc = concat!("Reads (`content::declare_reads!`):", $(" ", stringify!($part), " (", stringify!($policy), ")"),*)]
        #[derive(Clone, Copy, Debug)]
        $vis struct $name;

        impl $crate::Declared for $name {
            const READS: &'static [$crate::reload::ReadDeclaration] = &[$(
                $crate::reload::ReadDeclaration {
                    part: $crate::reload::ContentPart::$part,
                    policy: $crate::reload::ReloadPolicy::$policy,
                }
            ),*];
        }

        const _: () = assert!(
            $crate::reload::distinct_parts(<$name as $crate::Declared>::READS),
            "a part is declared twice"
        );

        $($crate::__declare_read!($name, $part, $policy);)*
    };
}

/// One part of [`declare_reads!`]: the trait its policy implements.
#[doc(hidden)]
#[macro_export]
macro_rules! __declare_read {
    ($name:ident, $part:ident, ReadAtUse) => {
        impl $crate::ReadsNow<$crate::parts::$part> for $name {}
    };
    ($name:ident, $part:ident, Reconcile) => {
        impl $crate::ReadsNow<$crate::parts::$part> for $name {}
    };
    ($name:ident, $part:ident, Pin) => {
        impl $crate::ReadsPinned<$crate::parts::$part> for $name {}
    };
}
