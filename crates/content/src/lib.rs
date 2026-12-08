//! Game content: the kinds and their schema, loading, validation, the versioned immutable store and the model of live
//! reload (`docs/spec/content/format.md`, `docs/spec/content/reload.md`).
//!
//! A [`Content`] is one version: the files it was built from ([`Source`]), a table per kind and the derived indexes,
//! each shared through an `Arc` with the versions that did not change it, typed IDs, definitions that are not `Clone`.
//! Readers see a version through a [`View`] of the parts they declared ([`declare_reads!`]), borrow definitions for
//! one step and keep only their IDs.
//!
//! A version comes from a folder ([`load`]), from content built in code ([`ContentBuilder`]), or from a [`ChangeSet`]
//! applied to another version ([`prepare`]); all go through the same checks and report every [`Problem`] with its
//! file, line, field and reason. [`prepare`] also says what changed, per part ([`Diff`]). [`Versions`] keeps the
//! versions a server retains, its development overlay, the staged dry run and the change sets of rollbacks; the host
//! and the simulator share it.
//!
//! Kinds: [`MapDef`] (with its [`Grid`]), [`PortalDef`] and [`WorldSettings`] (format 1); the game data of format 2
//! (`docs/plan/phase-4.md`): [`ItemDef`], [`CardDef`], [`SkillDef`], [`MonsterDef`] (large kinds, read per file into
//! chunks: [`ChunkedTable`]), [`Shells`], [`Runes`], [`Cellons`], [`Tattoos`], [`Classes`] and [`Texts`] (every
//! language and the BCard templates). Definitions carry their effect slots decoded (`effects`). The server data of
//! format 3 (`docs/plan/phase-5.md`, D80): [`Spawns`] (placements of monsters and NPCs, one file per map),
//! [`MonsterDrops`] and [`MapDrops`], and [`Progression`] (experience, gold, regeneration, revive, ground items, AI
//! timings). The server data of format 4 (`docs/plan/phase-6.md`, D125): [`Specialists`] (the specialist cards' rules
//! and tables) and [`Companions`] (the partners' and pets').

mod assemble;
mod builder;
mod data;
mod diff;
mod digest;
pub mod index;
mod load;
pub mod parts;
mod prepare;
pub mod probe;
mod references;
pub mod removal;
mod source;
pub mod status;
pub mod testing;
mod version;
mod versions;
mod view;

// The kinds and their building blocks live in `content-kinds`; these keep their `crate::` paths here and their
// `content::` paths outside.
pub use content_kinds::reload;
use content_kinds::{chunk, grid, kinds, problem, table};

/// The effect model and decode table definitions carry (`effects`), for readers of the content that do not depend on
/// it themselves (the host's reports).
pub use effects;

pub use builder::{BUILDER_MAPS, BUILDER_PORTALS, ContentBuilder};
pub use chunk::{ChunkedTable, IDS_PER_FILE, NumberedId};
pub use content_kinds::fnv1a;
pub use data::Gaps;
pub use diff::{Changes, Diff, Touched};
pub use grid::{CellFlags, CellPos, Grid, GridError, TextGridError};
pub use index::PortalsOn;
pub use kinds::bazaar::{
    BazaarCategory, BazaarKeys, BazaarRules, BazaarRulesDoc, BazaarSubCategory, BazaarTier, ItemFacts, ListingFee,
    MAX_DURATIONS, Medal, MedalTier, level_band,
};
pub use kinds::card::{CARD_EFFECTS, CardDef, CardDoc, CardSlot, Category, Disposition, OnExpiry};
pub use kinds::card_upgrade::{
    Blessing, BlessingCard, BlessingGem, CardGroup, CardStones, CardUpgradeStep, CardUpgrades, FreeScroll,
    GroupMaterial, MAX_CARD_UPGRADE, PERFECTION_LIMITS, PerfectionEffects, PerfectionStep, PerfectionWeights, Sigil,
    UpgradeBuff, WingsItem, WingsLook,
};
pub use kinds::class::{ByKind, ClassDoc, ClassStats, Classes, ClassesDoc};
pub use kinds::companion::{
    AgilityGain, ByAttack, CompanionExperience, CompanionRegeneration, Companions, CompanionsDoc, Decimal, HpCurve,
    Limits, MAX_COMPANION_LEVEL, MAX_RANK, MeleeRanged, Member, MpCurve, OwnerMultipliers, PartnerCard, PartnerCards,
    PartnerGear, PetBuffs, RaceStats, Rank, Revival, Shares,
};
pub use kinds::cost::{Material, RATE_UNIT};
pub use kinds::dialog::{DialogDef, DialogDoc, Dialogs, DialogsDoc, SERVICE_RUNS, SignDef, SignDoc};
pub use kinds::drop::{Drop, DropDoc, MapDropDef, MapDropDoc, MapDrops, MapDropsDoc, MonsterDrops, MonsterDropsDoc};
pub use kinds::effect::{CardEffectDoc, EffectDoc, MonsterEffectDoc, ScaleName, Slot, parse_bcard};
pub use kinds::family::{
    FamilyCreate, FamilyExperience, FamilyHistory, FamilyMembers, FamilyRules, FamilyRulesDoc, FamilyTexts,
    FamilyUpgrade, FamilyUpgradeItem, FamilyUpgradeKind, MAX_FAMILY_LEVEL,
};
pub use kinds::format::{FORMAT, FormatDoc};
pub use kinds::formula::{
    BaseConstants, Combine, CritConstants, CritMidpoint, CritReceivedChance, CritReceivedDamage, DEFAULT_LEVEL_BANDS,
    ELEMENTS, ElementConstants, ElementTaken, FactorBand, Formula, FormulaDoc, HiddenDefencePlace, HitConstants,
    LowDamage, Mismatch, PctMaxHp, Plus15, PvpConstants, PvpDisplay, RangePenalty, RoundingChoice, Switches,
    UPGRADE_LEADS, UpgradeConstants,
};
pub use kinds::item::{
    AttackKind, CellonSlots, Crit, DEFAULT_STACK, Defence, Element, ElementDoc, Elements, Heal, ITEM_EFFECTS,
    ItemAttributes, ItemDef, ItemDoc, ItemFlag, ItemStats, Miniland, POCKET_SLOTS, Resistances, Sex, ShellItem,
    ShellKind, Specialist, Unknown, Usage, XpTable,
};
pub use kinds::map::{MapAttributesRef, MapDef, MapDoc, MapFlag, MapFlags};
pub use kinds::monster::{
    AddedDefence, MONSTER_SKILLS, MONSTER_SLOTS, MonsterAttack, MonsterDef, MonsterDefence, MonsterDoc, MonsterEffect,
    MonsterSkill, MonsterSkillDoc, Race,
};
pub use kinds::names::{Name, class_name};
pub use kinds::portal::{Destination, PortalDef, PortalDoc};
pub use kinds::progression::{
    Ai, ClassRegen, ClassRegenDoc, DropRulesDoc, ExperienceDoc, GOLD_ITEM, GoldDoc, Ground, GroupShare, GroupsDoc,
    LevelBand, LevelTimes, Penalty, Progression, ProgressionDoc, Rates, RegenerationDoc, Revive,
};
pub use kinds::recipe::{Producer, RecipeDef, RecipeDoc, Recipes, RecipesDoc};
pub use kinds::rules::{
    AmuletEffect, ConvertSlot, GoldScroll, MAX_RARITY, PartnerConversion, PartnerResult, Perfume, PerfumeBand,
    PerfumeRow, Protection, Rarity, RarityAmulet, RaritySuccess, RarityWeight, SumStep, UpgradeRules, UpgradeRulesDoc,
    UpgradeStep,
};
pub use kinds::shop::{
    MapShops, SHOP_RARITY, ShopDef, ShopDoc, ShopFileDoc, ShopItem, ShopItemDoc, ShopSkill, ShopTabDoc, Shops,
};
pub use kinds::skill::{
    Cell, ClassLevels, Combo, SKILL_EFFECTS, SkillAffects, SkillAttack, SkillDef, SkillDoc, SkillHit, SkillKind,
    SkillTarget,
};
pub use kinds::social::{
    ChatRules, ChatScope, FriendRules, GroupRules, MAX_GROUP_MEMBERS, NoteRules, SocialRules, SocialRulesDoc,
};
pub use kinds::spawn::{
    MAX_DIR, MONSTER_DIR, MapSpawns, MonsterSpawnDoc, NpcExtras, NpcSpawnDoc, SpawnDef, SpawnFileDoc, Spawns,
};
pub use kinds::specialist::{
    ByPointKind, FreePoints, LevelBonus, MAX_CARD_LEVEL, PointKind, Points, SpecialistExperience, Specialists,
    SpecialistsDoc, Tier, Transform, UpgradeCap, Wings,
};
pub use kinds::text::{Lang, Template, TemplateDoc, Templates, TemplatesDoc, TextReport, Texts, placeholders};
pub use kinds::upgrade::{
    CellonOptionDef, CellonOptionDoc, Cellons, CellonsDoc, FIRST_ARMOR_SHELL_OPTION, GradeRanges, RuneDef, RuneDoc,
    RuneLevelDoc, RuneLimits, Runes, RunesDoc, ShellCategory, ShellCategoryDoc, ShellDraw, ShellDrawDoc, ShellGrade,
    ShellOptionDef, ShellOptionDoc, Shells, ShellsDoc, TattooDef, TattooDoc, TattooEffects, Tattoos, TattoosDoc,
};
pub use kinds::upgrade_costs::{
    CarvingSide, CarvingSides, CellonCost, CellonCosts, RuneCarving, RuneScrolls, RuneStep, ShellApply, ShellIdentify,
    ShellRules, ShellUpgradeItems, ShellUpgradeMode, ShellUpgradeModes, ShellUpgradeStep, TattooChange, TattooCosts,
    TattooLearn, TattooStep,
};
pub use kinds::world::{
    BaseSpeedDoc, ChatLink, Economy, EconomyDoc, FullPotion, MapsDoc, Place, PlaceDoc, PortalRulesDoc,
    Respawn as SavePoint, RespawnDoc, SavesDoc, StartDoc, StartItem, StartItemDoc, StartPoint, StartSkillsDoc, TaxDoc,
    WalkDoc, WalkRules, WorldDoc, WorldSettings, WorldSettingsRef,
};
pub use load::{load, load_version, read_folder, read_folder_under, read_folder_with};
pub use parts::{Declared, ReadsNow, ReadsPinned};
pub use prepare::{Prepared, Timings, prepare, prepare_recorded};
pub use problem::{Location, Problem, Reason, Refused};
pub use source::{
    BAZAAR_FILE, CARDS_FOLDER, CELLONS_FILE, CLASSES_FILE, COMPANIONS_FILE, ChangeSet, DIALOGS_FILE, DROPS_FOLDER,
    EQUIPMENT_FILE, FAMILIES_FILE, FORMAT_FILE, FORMULA_FILE, GRID_EXTENSION, GRIDS_FOLDER, ITEMS_FOLDER,
    MAP_DROPS_FILE, MAPS_FOLDER, MONSTER_DROPS_FOLDER, MONSTERS_FOLDER, PORTALS_FOLDER, PROGRESSION_FILE, RECIPES_FILE,
    RUNES_FILE, SHELLS_FILE, SHOPS_FOLDER, SKILLS_FOLDER, SOCIAL_FILE, SPAWNS_FOLDER, SPECIALISTS_FILE, Source,
    TATTOOS_FILE, TEMPLATES_FILE, TEXT_EXTENSION, TEXTS_FOLDER, UPGRADES_FOLDER, WORLD_FILE, chunk_path, grid_path,
    shops_path, spawns_path, text_path,
};
pub use table::{Definition, Table};
pub use version::{Content, ContentVersion};
pub use versions::{Committed, Origin, PlanId, Rollback, RollbackError, StageError, VersionInfo, Versions};
pub use view::{PinnedView, ReadLog, ReadRecord, TemplateText, View};
