//! Reload policies (plan §7.1, `docs/spec/content/reload.md` §3): the parts of the content, and what a reader of a
//! part does when a new version is committed. The policy is the reader's, not the part's (decision D37): a reader that
//! keeps state derived from a part declares `Reconcile` and registers the reconciler; one that keeps nothing declares
//! `ReadAtUse`. Readers declare their parts with `content::declare_reads!`.

/// A kind of content: one table of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentKind {
    /// Maps and their grids ([`crate::MapDef`]).
    Map,
    /// Portals between maps ([`crate::PortalDef`]).
    Portal,
    /// The world settings ([`crate::WorldSettings`]): one document, not a table of definitions.
    World,
    /// Items ([`crate::ItemDef`]).
    Item,
    /// Buff cards ([`crate::CardDef`]).
    Card,
    /// Skills ([`crate::SkillDef`]).
    Skill,
    /// Monsters and NPCs ([`crate::MonsterDef`]).
    Monster,
    /// Shell options and their draw tables ([`crate::Shells`]).
    ShellOption,
    /// Carved runes ([`crate::Runes`]).
    Rune,
    /// Cellon options ([`crate::Cellons`]).
    CellonOption,
    /// Tattoo designs ([`crate::Tattoos`]).
    Tattoo,
    /// The class constants of the base stats ([`crate::Classes`]).
    ClassStats,
    /// The damage pipeline's constants and switches ([`crate::Formula`]): one document.
    Formula,
    /// The texts of every language and the BCard templates ([`crate::Texts`]).
    Text,
    /// Placements of monsters and NPCs on maps ([`crate::Spawns`]).
    Spawn,
    /// Drop lists of monsters and maps ([`crate::MonsterDrops`], [`crate::MapDrops`]).
    Drop,
    /// The progression tables and constants ([`crate::Progression`]).
    Progression,
    /// The specialist cards' rules and tables ([`crate::Specialists`]).
    Specialists,
    /// The companions' rules and tables ([`crate::Companions`]).
    Companions,
    /// The NPC dialogs of the client ([`crate::Dialogs`]).
    Dialog,
    /// NPC shops ([`crate::Shops`]).
    Shop,
    /// Crafting recipes ([`crate::Recipes`]).
    Recipe,
    /// The equipment upgrade rules ([`crate::UpgradeRules`]): one document.
    UpgradeRules,
    /// Chat, groups, friends and notes ([`crate::SocialRules`]): one document.
    SocialRules,
    /// Families ([`crate::FamilyRules`]): one document.
    FamilyRules,
    /// NosBazaar ([`crate::BazaarRules`]): one document.
    BazaarRules,
}

impl ContentKind {
    /// Its name in documents and messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Portal => "portal",
            Self::World => "world",
            Self::Item => "item",
            Self::Card => "card",
            Self::Skill => "skill",
            Self::Monster => "monster",
            Self::ShellOption => "shell option",
            Self::Rune => "rune",
            Self::CellonOption => "cellon option",
            Self::Tattoo => "tattoo design",
            Self::ClassStats => "class",
            Self::Formula => "formula",
            Self::Text => "text",
            Self::Spawn => "spawn",
            Self::Drop => "drop",
            Self::Progression => "progression",
            Self::Specialists => "specialists",
            Self::Companions => "companions",
            Self::Dialog => "dialog",
            Self::Shop => "shop",
            Self::Recipe => "recipe",
            Self::UpgradeRules => "upgrade rules",
            Self::SocialRules => "social rules",
            Self::FamilyRules => "family rules",
            Self::BazaarRules => "bazaar rules",
        }
    }
}

/// What a reader does when the content it read changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReloadPolicy {
    /// Keeps nothing derived: every use reads the current version.
    ReadAtUse,
    /// Keeps derived state and repairs it at the commit step (its reconciler).
    Reconcile,
    /// A running activity keeps the version it started with.
    Pin,
}

/// A part of the content: a kind, or a group of a kind's fields that live state derives from differently. Each reader
/// declares every part it reads, with its own policy ([`ReadDeclaration`]); what a change of each part does to the
/// live world is in `docs/spec/content/reload.md` §2 and `docs/plan/phase-3.md`, "Every kind and what a reload does
/// to it".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentPart {
    /// A map's grid and the client map it is drawn as (a changed client map changes both: decision D36); the maps
    /// that exist.
    MapGrid,
    /// A map's name, music, flags and linked map.
    MapAttributes,
    /// Portals.
    Portals,
    /// The world settings but the base speeds.
    WorldSettings,
    /// The base speed per class.
    BaseSpeed,
    /// What the stat sheet and the equip and inventory rules read of an item: kind, slot, classes, sex, levels,
    /// damage, defences, element, effects, specialist data, pocket and stack.
    ItemStats,
    /// What the client shows of an item from its own files, and its shop and trade flags: name, description, price,
    /// icon, flags, look.
    ItemAttributes,
    /// Buff cards.
    Cards,
    /// Skills.
    Skills,
    /// Monsters and NPCs.
    Monsters,
    /// Shell options, their categories and draw tables.
    Shells,
    /// Carved runes and what carving gives at each level.
    Runes,
    /// Cellon options.
    Cellons,
    /// Tattoo designs.
    Tattoos,
    /// The class constants of the base stats (`classes.toml`).
    BaseStats,
    /// The damage pipeline's constants and switches (`formula.toml`).
    Formula,
    /// Every language's texts and the BCard templates.
    Texts,
    /// Placements of monsters and NPCs on maps.
    Spawns,
    /// Monster and map drop lists.
    Drops,
    /// The progression tables and constants (`progression.toml`).
    Progression,
    /// The specialist cards' rules and tables (`specialists.toml`).
    SpecialistRules,
    /// The companions' rules and tables (`companions.toml`).
    CompanionRules,
    /// What each NPC dialog's buttons send (`dialogs.toml`).
    Dialogs,
    /// NPC shops (`shops/<map>.toml`): their names, signs and rows.
    Shops,
    /// Crafting recipes (`recipes.toml`).
    Recipes,
    /// The equipment upgrade rules (`upgrades/equipment.toml`).
    UpgradeRules,
    /// Chat, groups, friends and notes (`social.toml`).
    SocialRules,
    /// Families (`families.toml`).
    FamilyRules,
    /// NosBazaar (`bazaar.toml`).
    BazaarRules,
}

impl ContentPart {
    /// Every part.
    pub const ALL: [Self; 29] = [
        Self::MapGrid,
        Self::MapAttributes,
        Self::Portals,
        Self::WorldSettings,
        Self::BaseSpeed,
        Self::ItemStats,
        Self::ItemAttributes,
        Self::Cards,
        Self::Skills,
        Self::Monsters,
        Self::Shells,
        Self::Runes,
        Self::Cellons,
        Self::Tattoos,
        Self::BaseStats,
        Self::Formula,
        Self::Texts,
        Self::Spawns,
        Self::Drops,
        Self::Progression,
        Self::SpecialistRules,
        Self::CompanionRules,
        Self::Dialogs,
        Self::Shops,
        Self::Recipes,
        Self::UpgradeRules,
        Self::SocialRules,
        Self::FamilyRules,
        Self::BazaarRules,
    ];

    /// The kind it belongs to.
    #[must_use]
    pub const fn kind(self) -> ContentKind {
        match self {
            Self::MapGrid | Self::MapAttributes => ContentKind::Map,
            Self::Portals => ContentKind::Portal,
            Self::WorldSettings | Self::BaseSpeed => ContentKind::World,
            Self::ItemStats | Self::ItemAttributes => ContentKind::Item,
            Self::Cards => ContentKind::Card,
            Self::Skills => ContentKind::Skill,
            Self::Monsters => ContentKind::Monster,
            Self::Shells => ContentKind::ShellOption,
            Self::Runes => ContentKind::Rune,
            Self::Cellons => ContentKind::CellonOption,
            Self::Tattoos => ContentKind::Tattoo,
            Self::BaseStats => ContentKind::ClassStats,
            Self::Formula => ContentKind::Formula,
            Self::Texts => ContentKind::Text,
            Self::Spawns => ContentKind::Spawn,
            Self::Drops => ContentKind::Drop,
            Self::Progression => ContentKind::Progression,
            Self::SpecialistRules => ContentKind::Specialists,
            Self::CompanionRules => ContentKind::Companions,
            Self::Dialogs => ContentKind::Dialog,
            Self::Shops => ContentKind::Shop,
            Self::Recipes => ContentKind::Recipe,
            Self::UpgradeRules => ContentKind::UpgradeRules,
            Self::SocialRules => ContentKind::SocialRules,
            Self::FamilyRules => ContentKind::FamilyRules,
            Self::BazaarRules => ContentKind::BazaarRules,
        }
    }

    /// Its name in reports: `map grid`, `map attributes`, `portals`, `world settings`, `base speed`, `item stats`,
    /// `item attributes`, `cards`, `skills`, `monsters`, `shells`, `runes`, `cellons`, `tattoos`, `base stats`,
    /// `formula`, `texts`, `spawns`, `drops`, `progression`, `specialist rules`, `companion rules`, `dialogs`, `shops`,
    /// `recipes`, `upgrade rules`, `social rules`, `family rules`, `bazaar rules`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MapGrid => "map grid",
            Self::MapAttributes => "map attributes",
            Self::Portals => "portals",
            Self::WorldSettings => "world settings",
            Self::BaseSpeed => "base speed",
            Self::ItemStats => "item stats",
            Self::ItemAttributes => "item attributes",
            Self::Cards => "cards",
            Self::Skills => "skills",
            Self::Monsters => "monsters",
            Self::Shells => "shells",
            Self::Runes => "runes",
            Self::Cellons => "cellons",
            Self::Tattoos => "tattoos",
            Self::BaseStats => "base stats",
            Self::Formula => "formula",
            Self::Texts => "texts",
            Self::Spawns => "spawns",
            Self::Drops => "drops",
            Self::Progression => "progression",
            Self::SpecialistRules => "specialist rules",
            Self::CompanionRules => "companion rules",
            Self::Dialogs => "dialogs",
            Self::Shops => "shops",
            Self::Recipes => "recipes",
            Self::UpgradeRules => "upgrade rules",
            Self::SocialRules => "social rules",
            Self::FamilyRules => "family rules",
            Self::BazaarRules => "bazaar rules",
        }
    }
}

/// A reader's declaration: it reads this part, under this policy. Systems register theirs (`game-api`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReadDeclaration {
    /// What it reads.
    pub part: ContentPart,
    /// What it does on a change.
    pub policy: ReloadPolicy,
}

/// Whether no part is declared twice: checked at compile time by `content::declare_reads!`.
#[must_use]
pub const fn distinct_parts(reads: &[ReadDeclaration]) -> bool {
    let mut i = 0;
    while i < reads.len() {
        let mut j = i + 1;
        while j < reads.len() {
            if reads[i].part as u8 == reads[j].part as u8 {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// Whether `reads` declares `part`, to be read at the current version (`ReadAtUse` or `Reconcile`) when `pinned` is
/// false, or at a pinned one (`Pin`) when it is true.
#[must_use]
pub const fn declares(reads: &[ReadDeclaration], part: ContentPart, pinned: bool) -> bool {
    let mut i = 0;
    while i < reads.len() {
        if reads[i].part as u8 == part as u8 {
            return matches!(reads[i].policy, ReloadPolicy::Pin) == pinned;
        }
        i += 1;
    }
    false
}
